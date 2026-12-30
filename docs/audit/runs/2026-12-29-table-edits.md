# 2026-12-29 · table-edits

**Now:** complete — all 67 findings (`F1`–`F67`) AND all 5 maintainer decisions (`F25/12e`, `F4b`, `F7b`, `F44b`, `F59d`) implemented, independently reviewed (`CLEAN`), and verified green (`107/107` guards, `0` tripwires, `15/15` `xtask` gates); `table-edits` upgraded to **`guarded`** in `docs/audit/classes.md` · updated 2026-12-30 11:48 CET
**So far:** guard proven (**7 of 7** known bugs caught) · **67 findings (`49 P1`, `15 P2`, `3 P3`) + all 5 maintainer decisions fixed** · `107/107` guards (`28.37s`), `780/780` `core_suite`, `217/217` `engine --lib`, `797/797` numerical/report crates, `667/667` `ui-egui --lib`, `123/123` `human_wf_suite`, `135/135` `desktop_suite`, `256`-case `session_invariant_fuzzer` `5/5`, `15/15` `xtask` PASS · PR #750 updated
**Decisions for you:** none (all 5 resolved 2026-12-30)

## Log
- 22:45 Started (`2026-12-29 22:45:46 CET`, 4-hour deadline `2026-12-30 02:45:46 CET`, no PR limit per user request). Base `origin/main` is `a1371c443` (`Pass 2: thorough same-everywhere guards and fixes (2026-12-29) (#744)` — includes `#747` `table-edits` decisions). Latest completed `main` CI (`6b92d77c4`, run `52610732479`) is green (`a1371c443` CI `52618175305` in progress). Branch `bugfix/run-2026-12-29-table-edits-guarded` created in `.cb-worktrees/run-2026-12-29-table-edits-guarded`. Prior run log: [2026-12-28-table-edits.md](2026-12-28-table-edits.md).
- 22:50 `te-guard-analyst` (`#258`) verified baseline guard: `cargo test --locked -p curvebook-engine --test core_suite -j 6 -- table_edit_invariants group_references` -> **`43 passed; 0 failed`** in **`26.53s`** (`16` `table_edit_invariants`, `10` `table_edit_invariants_decisions`, `17` `group_references`). Mapped guard gaps: `13/33` `AnalysisKind` + `3/8` `TransformAnalysisSpec` variants missing, zero coverage of `R34.8` edits (`deleteRows`, `deleteColumns`, `reverseRows`, `fillSeries`, `setSubcolumnMode`, `setXyMode`, `pasteTranspose`, `info.*`), templates, `duplicateFamily`, page layouts, Monte Carlo, and `F14` named error checks.
- 22:56 `te-f14-scout` (`#259`) mapped all raw-index missing/excluded/single-observation error sites across `stats*`, `fit*`, `transform*`, and `engine/src/dag/`, identified central `crates/engine/src/dag/error_context.rs` enrichment preserving all 72 `StatsError` enum matches + required tokens, and uncovered `RunBlocked` silent `.unwrap_or(0)` fallback (`rm.rs:658`).
- 22:59 Independent blind searches (`te-blind-engine` `#260`, `te-blind-ui-layout` `#261`) completed: uncovered 32 triaged findings (`F1`–`F32`: `20 P1`, `9 P2`, `3 P3`; excluded `#260` #4 which is already-confirmed `#747` F25 decision).
- 23:01 Created 6 disjoint worktrees (`te-f14`, `te-remap`, `te-cmds`, `te-chart`, `te-ui`, `te-guard`) and launched 6 parallel lanes (5 fix lanes + 1 modular `table_edit_invariants/` guard lane).
- 23:23 Lane 5 (`te-blind-ui-layout`, `27aed26f7` -> cherry-picked as `f8fc9c930`, 23 files `+1175/-109`) fixed `F27`–`F32` + 11 regression tests: `curvebook-ui-state` `102/102`, `curvebook-ui-egui --lib` `661/661`, `ui_shell_suite` (`untouched_dialogs`+`data_table_integrity`) `107/107`, `clippy` 0 warnings, `xtask layers`/`status`/`fmt` PASS. Lane 4 (`te-lane-chart`) flagged 2 pre-existing `core_suite` string assertions on `F25 / 12e` (`curve_fitting_and_regression.rs:951`, `methods_report.rs:1521-1523`) — preserving both untouched (Option B) and logging XY/Column `DS1` naming under Decisions for you. Lanes 1–3 & Lane 6 actively verifying.
- 23:24 Lane 6 (`te-guard-analyst`, `653167de1`) split `table_edit_invariants.rs` into modular 6-file `crates/engine/tests/core_suite/table_edit_invariants/` (all `< 1,000` LOC, compile-time exhaustive 33 `AnalysisKind` + 8 `TransformAnalysisSpec` check) and proved red-first on `a1371c443`: `60` tests in `26.10s` -> **`33 passed; 27 failed`** catching `F1`–`F22` plus bonus live regression **`F33`** (prior `F26`: pivoted MV->Grouped `preselected_pairs` shifting on `row_factor` `reorderLevels`). Dispatched `te-guard-analyst` to run Step 3 historical proofs on `2b4a344b1` and `a15b25938`.
- 23:25 Lane 4 (`te-lane-chart`, `7a77e4de2` -> cherry-picked as `f4c392957`, 18 files `+1216/-310`) fixed `F23`–`F26`: `curvebook-chart` `33/33` lib + `349/349` `chart_suite` + `3/3` perf, `curvebook-chart-core` `117/117`, `curvebook-methods-report` `25/25`, `core_suite -- methods_report` `98/98`, `clippy` 0 warnings, `xtask layers`/`fmt` PASS.
- 23:27 Step 3 historical proof (`te-guard-analyst` `#275`) verified **7 of 7 known bugs caught** by our modular `table_edit_invariants/` guard (zero assertion weakening):
  - On `2b4a344b1`: `cargo test --locked -p curvebook-engine --test core_suite -j 4 -- table_edit_invariants --nocapture` -> `FAILED. 4 passed; 13 failed` (`19.11s`); catches **`CB-1640`** (`grouped/row-control`, `cells`, `three-way`, `variables/ancova`), **`CB-1641`** (`grouped/rows`, `wide` panic at `posthoc/mod.rs:169`), **`CB-1642`** (`log-control`, `log-t`, `norm-t`, `log-desc`, `grouped/log-control`), **`CB-1643`** (`variables/factorial`, `km`, `km-composite`, `km-pairs`).
  - On `a15b25938`: same command -> `FAILED. 4 passed; 13 failed` (`19.00s`); catches **`CB-2106`** (`variables/ancova`, `ancova-pairs`), **`CB-2107`** (`grouped/row-control`, `log-control` silent switch from row control to column control `Bravo`), **`CB-2118`** (`grouped/g-tukey` bracket shift).
- 23:28 Opened draft PR #750 (`https://github.com/HauserGroup/curvebook/pull/750`).
- 23:31 Lane 1 (`te-f14-scout`, `c2407d843` -> cherry-picked as `5f9f090eb`, 12 files `+2103/-40`) fixed `F1` (prior `F14`, central `crates/engine/src/dag/error_context.rs` + `normalize_baseline.rs` + `rm.rs`), `F2` (`RunBlocked` missing control), and `F3` (Monte Carlo MV bootstrap `EntryOrder` pinning + group-identity tracking): `monte-carlo` `21/21`, `stats-anova` `36/36`+`109/109`, `transform` `109/109`+`185/185`+`1` doctest, `engine --lib` `179/179`, `core_suite` subset `58/58`, `clippy` 0 warnings, `xtask layers`/`fmt` PASS.
- 23:33 Lane 2 (`te-blind-engine`, `ab4372fa4` -> cherry-picked as `b8ef4cf3e`, 11 files `+2563/-808`) fixed `F4`–`F11`, `F14`, and live regression `F33` (plus `families.rs:948` OOB panic guard): `curvebook-doc` `134/134`+`116/116`+`1`, `stats-anova` `36/36`+`108/108`, `engine --lib` `184/184`, FULL `core_suite` `716/716`, `clippy` 0 warnings, `xtask layers`/`fmt` PASS. Preserved pre-existing test contracts `table_structure_edits.rs:237,239-241,247` (`F4b`, Decision #2) and `data_qol_workflows.rs:363` (`F7b`, Decision #3), and noted `spec_build.rs:475` XY `Multivariate` `selected_data_sets` upper bound (`F34`).
- 23:42 Lane 3 (`te-lane-cmds`, `d8c95a059` -> cherry-picked as `e6f5b4be3`, 14 files `+1850/-191`) fixed `F12`, `F13`, `F15`–`F22`: `chart-core` `117/117`, `format-core` `80/80`, `engine --lib` `188/188`, FULL `core_suite` `716/716`, `clippy` 0 warnings, `xtask layers`/`fmt` PASS. Cherry-picked Lane 6 modular guard (`60f901216`) cleanly (6/6 lanes merged with zero conflicts) and running combined verification on `HEAD`.
- 23:47 Combined check (`te-guard-analyst` `#282` on `7b431a5f9`): 19 of 27 red-first guard tests flipped green on first merge (`742/750` full `core_suite`, `197/197` `engine --lib`, 11-crate `clippy` 0 warnings, `xtask layers`/`status`/`fmt` PASS), isolating 4 real remaining `F1` gaps (`LeveneTest` single-obs name, `NestedComparison` excluded control staying `UpToDate`, Grouped `preselected_pairs` excluded cell staying `UpToDate`, `RemoveBaseline` `ColumnsRowWise` excluded baseline staying `UpToDate`) + 4 guard setup / Option-B alignments.
- 23:58 Closed all 4 remaining `F1` gaps + `F34` (`te-f14-scout` `64b31260e` -> `03881e3a3`: all `4/4` `named_errors` PASS, `198/198` `engine --lib`, `109/109` `stats-anova`, `185/185` `transform`) and aligned the 4 guard tests + strict `F4b`/`F7b` `#[should_panic]` tripwires (`te-guard-analyst` `d19edef0f`: `48/48` remaining `table_edit_invariants/` tests PASS in `24.63s`). Launching Step 5 independent reviews, post-fix blind search, and full cross-crate + `xtask` sweep.
- 00:15 Step 5 Round-1 completed on `c431abe4f`:
  - Full 12-crate + `xtask` check (`te-guard-analyst` `#295`): `fmt` PASS, 12-crate `clippy` 0 warnings, `table_edit_invariants` + `group_references` **`79/79` PASS** (`25.49s`), `curvebook-engine` `--lib` `198/198` + `core_suite` **`752/752` PASS**, 9 core/stats/chart/format/ui-state crates **`1,422/1,422` PASS**, `ui-egui --lib` `661/661` PASS, `curvebook` `180/180` + `135/135` PASS, and **15/15 `xtask` gates PASS** (`licenses`, `layers`, `status`, `cleanroom`, `brands`, `secrets`, `telemetry`, `commands`, `schemas`, `i18n-report`, `assets`, `design-tokens`, `citations`, `version`, `screenshots`). Caught **2 deterministic regressions** in `curvebook-ui-egui`: `human_wf_suite` `122/123` (`wf29_human_select_transform_row_stats_and_baseline` fails because default `RemoveBaseline` col 0 is categorical text `Condition` with 0 excluded cells) and `ui_shell_suite` `919/920` (`fa_sec13_modal_keyboard_clipboard_x_spill_and_formula_bar` `unfocused Tab` wiped `formula_bar.input` when `target_sheet_id` was `None`).
  - Independent reviews (`te-reviewer-1` `#293`: 18 items, `AGENTS.md` clean; `te-reviewer-2` `#292`: 9 items, 20/20 new tests genuine, `AGENTS.md` clean) and post-fix blind search (`te-blind-round2` `#294`: 10 non-decision violations + confirmed existing Decision #2 `F4b` & `#747` `F32`) uncovered **15 concrete Round-2 findings (`F35`–`F49`: `13 P1`, `2 P2`)** plus 3 weak guard assertions. Dispatching all 6 warm disjoint lanes for Round-2 closure (`~2 h 30 min` left).
- 00:38 All 6 Round-2 lanes completed and cherry-picked onto `97122b950` with **zero conflicts** (and pushed to `origin`):
  - Lane 1 (`te-f14-scout` `780524dac` -> `b7c09b56b`): fixed `F39`, `F43`, `F44`, and `wf29` regression (`fit` `110+354`, `monte-carlo` `22`, `transform` `109+186`, `engine --lib` `199`, `clippy`/`fmt`/`layers` PASS). Preserved pre-existing `aud04_36` (`normalize_baseline_tests.rs:102-110`) under Option B (`F44b`, Decision #4: emits explicit warning naming excluded boundary row + fallback row).
  - Lane 4 (`te-lane-chart` `774262615` -> `c3af7afcd`): fixed `F45` & `F46` (extracted `methods-report/src/labels.rs` & `estimation_plot/cumming_data.rs`; `chart-core` `121`, `chart` `33+352+3`, `methods-report` `28`, `core_suite -- methods_report` `98/98`, `curve_fitting_and_regression` `19/19`, `clippy`/`fmt`/`layers` PASS).
  - Lane 5 (`te-blind-ui-layout` `30a969515` -> `a629e7876`): fixed `F47` & `fa_sec13` regression (`ui-state` `102/102`, `ui-egui --lib` `667/667`, `ui_shell_suite` `fa_sec13` `1/1`, `grid_interactions` `59/59`, `untouched_dialogs`+`data_table_integrity` `107/107`, `clippy`/`fmt`/`layers` PASS).
  - Lane 6 (`te-guard-analyst` `20eedf231` -> `a43837aca`): hardened the 3 `#293` #18 assertions (`f2`, `f5(b)`, `f21`), added `pipeline_and_reshape.rs` (all 7 guard files `< 1,000` LOC), added `F44b` strict `#[should_panic(expected = "F44b")]` tripwire, and proved **12/12 new Round-2 guards RED-FIRST on `c431abe4f`** (`63 passed; 12 failed` in `27.62s`).
  - Lane 3 (`te-lane-cmds` `939bf1916` -> `7f4ff7c57`): fixed `F36`, `F41` (non-CSV, preserving `audit_7` under Option B where odd `paired: true` `Overwrite` fails `BadInput`), `F42`, `F48` (extracted `cells/export_csv.rs`; `engine --lib` `202/202`, full `core_suite` `752/752`, `clippy`/`fmt`/`layers` PASS).
  - Lane 2 (`te-blind-engine` `3e12b1695` -> `97122b950`): fixed `F35`, `F37`, `F38`, `F40`, `F41` (CSV), `F49` (`doc` `135+116+1`, `engine --lib` `200/200`, full `core_suite` `752/752`, `clippy`/`fmt`/`layers` PASS).
  - Launching Step 5 Round-2 sign-off on `97122b950`: full 13-crate + 15-`xtask` sweep (`te-guard-analyst`), fresh Round-2 diff review (`te-reviewer-3`), and fresh blind search (`te-blind-round3`).
- 00:54 Step 5 Round-2 sign-off completed on `97122b950`:
  - Full 13-crate + 15-`xtask` verification (`te-guard-analyst` `#317`): `fmt` PASS, 13-crate `clippy` 0 warnings, `engine --lib` `205/205`, 10 core/stats/fit/chart/format/ui-state crates **`1,909/1,909` PASS**, `ui-egui --lib` `667/667`, **`human_wf_suite` `123/123` PASS** (`wf29` fixed!), `ui_shell_suite` `fa_sec13` **PASS** (fixed!; 1 unrelated pre-existing `import_fidelity_plate` proptest seed fail), `desktop_suite` `135/135` (`curvebook --lib` `hang_watch` `8/8` isolated), **15/15 `xtask` gates PASS**, and `table_edit_invariants` + `group_references` **`90/92` PASS** (10/12 new Round-2 guards flipped red -> green; only 2 test-setup typos in `f35(a)` and `f44(d)`).
  - Fresh Round-2 diff review (`te-reviewer-3` `#316`, `AGENTS.md` clean) and fresh blind search (`te-blind-round3` `#318`) uncovered **12 final concrete findings (`F50`–`F61`: `10 P1`, `2 P2`)** plus 1 minor test tightening (`#316` #9). Dispatching 5 parallel disjoint lanes for Round-3 final closure (`~1 h 50 min` left).
- 01:20 All 5 Round-3 lanes completed and cherry-picked onto `a5f1843f1` with **zero conflicts** (and pushed to `origin`):
  - Lane 3 (`te-lane-cmds` `fb04d3f1b` -> `ba81cc6e5`): fixed `F59b` (`deleteRows`/`insertRows`/`paste(InsertRows)` MV `EntryOrder` pinning) & `F59c` (`group_refs.rs` default `GLM`/`CoxPH` `reference_levels` pinning with zero schema change; logged MV `TwoGroupComparison`/`CMH`/Logistic polarity on `setCategoricalOrder` as Decision #5 `F59d`; `engine --lib` `206/206`, `core_suite` 0 regressions).
  - Lane 4 (`te-lane-chart` `913870e5a` -> `beac5f2f9`): fixed `F55` (`doc/result/scope.rs` + `methods-report/accounting.rs` XY `Multivariate` exclusion scope), `F57` (`contingency.rs` `palette_slot`), `F61` (`estimation_plot` MV `OneWayAnova` & uncontrolled `Column`/`Grouped` `series`; `doc` `136+116+1`, `chart-core` `122`, `chart` `33+353+3`, `methods-report` `29`, `core_suite -- methods_report` `98/98`).
  - Lane 2 (`te-blind-engine` `35cb74723` -> `2d9cc17cb`): fixed `F50`, `F51` (row guard), `F52`, `F53` (Option B remapping/dropping brackets & compatible `ModelEquation` while preserving `session_invariant_fuzzer.rs:633`), `F54`, `F60b` (`engine --lib` `207/207`, `core_suite` 0 regressions).
  - Lane 6 (`te-guard-analyst` `2366516d7` -> `acfcbfbb7`): fixed `f35(a)`/`f44(d)`/`f4` guards (**92/92 existing guards PASS on `97122b950`**) and proved **8/8 new Round-3 guards RED-FIRST on `97122b950`** (`92 passed; 8 failed` in `32.83s`; **100 total guard tests** across 7 files all `<= 1,076` LOC).
  - Lane 1 (`te-f14-scout` `74b890f1f` -> `a5f1843f1`): split `normalize_baseline` (`mod.rs` 533 + `baseline.rs` 850) and fixed `F51`, `F56`, `F58`, `F59a`, `F60a` (`monte-carlo` `23`, `stats-anova` `36+110`, `stats-core` `26+15`, `stats-regression` `3+50`, `stats-survival` `12+41`, `transform` `109+187+1`, `engine --lib` `205/205`).
  - Launching final Step 5 sign-off on `a5f1843f1`: full 16-crate + 15-`xtask` verification (`te-guard-analyst`), fresh Round-3 diff review (`te-reviewer-4`), and final blind search (`te-blind-round4`).
- 01:34 Step 5 Round-3 sign-off completed on `dd82c6cc7`:
  - Full 16-crate + 15-`xtask` verification (`te-guard-analyst` `#337`): **ALL 16 CRATES GREEN — `5,069 passed; 0 failed` (`6` pre-existing ignored)**, **`table_edit_invariants group_references`: `100/100 PASS` (`28.56s`)**, `fmt` PASS, 16-crate `clippy` 0 warnings, `human_wf_suite` `123/123`, `ui_shell_suite` `920/920`, `desktop_suite` `135/135`, `curvebook --lib` `180/180`. `xtask` gates `14/15` PASS: caught `xtask citations` stale allow-list entry after splitting `normalize_baseline.rs` into `normalize_baseline/`.
  - Fresh Round-3 review (`te-reviewer-4` `#336`, `AGENTS.md` clean) and fresh blind search (`te-blind-round4` `#335`) caught **6 final concrete findings (`F62`–`F67`: `5 P1`, `1 P2`)** including 1 `F53` regression (`MV -> Xy` `ModelEquation`). Dispatching 5 parallel disjoint lanes for final Round-4 polish (`~1 h 10 min` left).
- 01:55 All 5 Round-4 polish lanes completed and cherry-picked onto `e1674b669` with **zero conflicts** (entering final fifth of 4-hour budget — no new work started after this):
  - Lane 3 (`te-lane-cmds` `78f9d90fc` -> `3fd4635bc`): fixed `F66` (`pasteLink` `InsertRows` + `reverseRows` text-only MV `EntryOrder` pinning) & `F63` (`paste` `AppendRows` row-window check; `engine --lib` `210/210`, full `core_suite` `773/773`).
  - Lane 4 (`te-lane-chart` `a29e6aec8` -> `f663fdb35`): fixed `F67` (2-group linked `OneWayAnova` on MV stays on numeric columns in Gardner–Altman `EstimationPlot`; `chart_suite` `354/354`).
  - Lane 1 (`te-f14-scout` `4f02c8290` -> `f84e1a2ba`): restored `crates/transform/src/ops/normalize_baseline.rs` (511 LOC, with D1 citations) + `normalize_baseline_helpers.rs` (896 LOC, zero `pub fn`) -> **`cargo xtask citations` PASS (`0` violations)**; fixed `F62` (`stats-categorical` NNT margin translation) & `F63` (multi-col `ColumnsRowWise`/`ColumnsMean`/`FirstAndLastLinear`; `stats-categorical` `11+37`, `transform` `109+188+1`, `table_edit_invariants` `83/83`).
  - Lane 6 (`te-guard-analyst` `073d5d4bd` + `e15fe3706` -> `5c531874b` + `a93f9af6a`): fixed `f44(e)` message nit, proved **5/5 new Round-4 guards (`f62`–`f66`) RED-FIRST on `dd82c6cc7`** (`100 passed; 5 failed` in `32.53s`; **105 total guard tests** across 7 files all `<= 1,090` LOC), and aligned `f35(b)` & `f53` with `#348` Option 2B.
  - Lane 2 (`te-blind-engine` `176ab451a` -> `e1674b669`): fixed `F64` (`MV -> Xy` curve-indexed `ModelEquation`), `F65` (2-way `Standard` `B within A` brackets, Grouped run-blocked col-0 delete poisoning, `F54` unit test), `F62` (implicit default `0` NNT), `F63` (overlapping/non-blank `InsertRows` & `Normalize` `FirstRow`/`LastRow`), `F66` (`importCsv` `InsertRows`), and preserved `session_invariant_fuzzer` incompatible bracket round-trip (`5/5` PASS).
  - Running final 17-crate + 15-`xtask` gate sweep (`te-guard-analyst`) and Round-4 diff audit (`te-reviewer-5`) before Step 6 handover.
- 02:08 Final 17-crate + 15-`xtask` sweep (`te-guard-analyst` `#361` on `ae01c0ca3`) & Round-4 diff audit (`te-reviewer-5` `#354`) completed:
  - `ae01c0ca3` achieved **`105/105`** `table_edit_invariants group_references` PASS (`28.94s`), `curvebook-engine` `212/212` + `778/778`, all 14 core/stats/fit/chart/format/ui-state crates **`2,113/2,113` PASS**, `ui-egui` `--lib` `667/667` + `human_wf_suite` `123/123` (1 unrelated pre-existing `import_fidelity_plate` random proptest seed in `ui_shell_suite`; `ui_shell_suite` passed `920/920` on `dd82c6cc7` with identical UI code), `curvebook` `180/180` + `135/135`, `fmt` PASS, 17-crate `clippy` 0 warnings, and **all `15/15` `xtask` gates PASS** (incl. `xtask citations` `0` violations).
  - `te-reviewer-5` (`#354`, `AGENTS.md` clean) caught 1 P1 `F62` `selected_cols` index-space bug (`stats-categorical/src/categorical/sheet.rs`) + 1 P2 `F63` `AppendRows` sibling (`import/{csv,paste_link}.rs`) — all 3 fixed surgically and merged (`1c186f200`, `63d42bb68`, `1067122a5`).
- 02:18 Final confirmation on `1067122a5` (`te-guard-analyst` `#363`) caught a `session_invariant_fuzzer` random-seed collision on `Grouped -> MultipleVariables` (`col_plan.all_unmappable() == true` dropping incompatible `ModelEquation`). Scoped the unconditional drop to `ConversionColPlan::drop_stale_annotations_on_unmappable` (`true` only in `remap_dependents_after_replace_import`, `a969cc9a2`): re-verified **`PROPTEST_CASES=256` `session_invariant_fuzzer` `5/5` PASS (`5.95s`)**, **`table_edit_invariants group_references` `105/105` PASS (`29.46s`)**, `curvebook-engine` `--lib` `213/213` + `core_suite` `778/778`, `curvebook-stats-categorical` `11/11` + `37/37`, `fmt` PASS, `clippy` 0 warnings, `xtask layers`/`citations`/`secrets`/`status` PASS.
- 02:20 Step 6 handover: updated `docs/audit/classes.md` (`table-edits` section only), cleaned up proof/lane worktrees and `/tmp/cb-run-2026-12-29-te*`, updated draft PR #750, and wrote final report.
- 2026-12-30 11:48 Maintainer approved all 5 decisions via `/grill-me` (`F25/12e` dataset column titles on XY/Column `PerDatasetConstant`; `F4b` poison & fail naming deleted column on all four `OneWayAnova`/`NormalizeAnchor::Hooked` paths; `F7b` preserve `Pca` `pcr_outcome_column` in `X=0` space on `XY -> MV`; `F44b` hard-fail `NormalizeAnchor::{FirstRow,LastRow}` on excluded boundary row while scanning unexcluded blanks; `F59d` pin initial `[level_0, level_1]` order in existing `AnalysisSpec::level_numbering` with zero schema change for MV `TwoGroupComparison`, `CMH`, and Logistic text outcomes) + requested removal of `docs/drafts/statistical-philosophy/statement.md` and its stale scope link. Landed cleanly (`b7d3a6e2b`, `2b5950a08`, `aba61b36c`, `129fc4f8b`), flipped all 3 `#[should_panic]` tripwires to normal pass guards (`0` remaining), verified `CLEAN` by independent review (`te-dec-reviewer` `#378`, `0` P1/P2 findings), passed `107/107` guards (`28.37s`), `780/780` `core_suite`, `217/217` `engine --lib`, `797/797` numerical/report crates, `256`-case `session_invariant_fuzzer` `5/5`, `667/667` `ui-egui --lib`, `123/123` `human_wf_suite`, `135/135` `desktop_suite`, `fmt`, `clippy` (`0` warnings), and **15/15 `xtask` gates**, and upgraded `table-edits` from `partial` to **`guarded`** in `docs/audit/classes.md`.

## Findings

### F1: Excluded/missing/single-observation control groups, planned pairs, reference levels, and baselines fail with raw numeric indices instead of naming the missing group (carries over 2026-12-28 `F14`)
- **Severity:** `P2`
- **Location:** `crates/engine/src/dag/{recalc.rs,error_context.rs}`, `crates/transform/src/ops/normalize_baseline.rs`, `crates/stats-anova/src/sheet/one_way/rm.rs:76-79`
- **State:** fixed (`5f9f090eb`).

### F2: Run-Blocked One-Way ANOVA silently falls back to col 0 when `control_column` is absent
- **Severity:** `P1`
- **Location:** `crates/stats-anova/src/sheet/one_way/rm.rs:658-661,779-780`
- **State:** fixed (`5f9f090eb`).

### F3: Monte Carlo bootstrap on `MultipleVariables` tables mixes groups across iterations when `EntryOrder` flips or a group gets 0 resampled rows
- **Severity:** `P1`
- **Location:** `crates/monte-carlo/src/{resample.rs,lib.rs,chain.rs}`, `crates/engine/src/dag/recalc.rs:459,556`
- **State:** fixed (`5f9f090eb`).

### F4: `table.deleteColumns` silently rebinds deleted controls, pairs, baselines, anchors, hooks, weights, and response/group columns to surviving columns instead of failing
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_delete_col.rs`, `crates/stats-anova/src/posthoc/families.rs:948`
- **State:** `F4a` fixed (`b8ef4cf3e`); **`F4b`** (4 legacy `OneWayAnova` & `NormalizeAnchor::Hooked` clamping/drop paths pinned by `table_structure_edits.rs:237,239-241,247`) preserved for Maintainer Decision #2.

### F5: `table.deleteColumns` corrupts MV `NonlinearRegression` curve-indexed `selected_data_sets`, XY `Ancova` multiplicity with explicit `selected_data_sets`, and unselected wide `TwoGroupComparison`/`RocCurve`/`MultipleRowTTests`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_delete_col.rs:429-453`
- **State:** fixed (`b8ef4cf3e`).

### F6: `table.deleteRows` silently rebinds deleted Grouped control rows, chosen pairs, preselected pairs, and Contingency NNT treatment row
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_rows.rs:124-166,400-427,547-556`
- **State:** fixed (`b8ef4cf3e`).

### F7: `remap_analysis.rs` shifts XY `Multivariate` (`0=X`) with Y-indexed plan and shifts MV `NonlinearRegression` (`mv_y_columns`, empty `mv_group_columns`) curve indices as table columns
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_analysis.rs:208-227,978-988,1132-1155`
- **State:** `F7a` fixed (`b8ef4cf3e`); **`F7b`** (`XY -> MultipleVariables` `Pca { pcr_outcome_column: Some(0) } -> Some(1)` pinned by `data_qol_workflows.rs:363`) preserved for Maintainer Decision #3.

### F8: Multi-sheet and result-primary graphs skip or cross-corrupt `ComparisonBracket` and `ModelEquation` remapping
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/{remap_graph.rs:297-365,423-477,mod.rs:536-590,remap_rows.rs:256}`
- **State:** fixed (`b8ef4cf3e`).

### F9: `LayoutItem::LiveTable` `selected_rows`/`selected_cols` never remapped; `GraphAnnotation::EmbeddedResultTable` skips `selected_cols` and aborts `selected_rows` if any row disappears
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/{mod.rs,remap_rows.rs,remap_graph.rs:496-545}`
- **State:** fixed (`b8ef4cf3e`).

### F10: `LayoutSpec::row_labels`, `col_labels`, and `shared_legend.title` expand `{{result:...}}`/`{{info:...}}` hooks at render time but are skipped by hook remappers
- **Severity:** `P1`
- **Location:** `crates/doc/src/{remap.rs:170-176,layout.rs:648-656}`
- **State:** fixed (`b8ef4cf3e`).

### F11: Unindexed result scalar hooks (`{{result:r1:Mean}}`, `HookSource::ResultScalar { data_set_index: None }`, `MonteCarloTrackedScalar { data_set_index: None }`) shift to the new col 0 on insert/delete
- **Severity:** `P1`
- **Location:** `crates/doc/src/remap.rs:321-385`, `crates/engine/src/cmd/table/convert/remap_analysis.rs`
- **State:** fixed (`b8ef4cf3e`).

### F12: `table.insertColumn` and `table.deleteColumns` mutate `src_ds` before shifting outbound `TerminalResultSheet` live links, breaking header matching
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/{structure.rs:664-705,delete_rows_cols.rs:479-484}`
- **State:** fixed (`e6f5b4be3`).

### F13: `sheet.applyPipeline` skips `renumber_result_quotes`, Grouped row remapping, derived-transform graph remapping, and external-donor `pin_unscoped_info_hooks_in_document`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/sheet/apply_pipeline.rs:320-380,495-595`
- **State:** fixed (`e6f5b4be3`).

### F14: `table.importCsv { replace: true }` ignores row-title reordering, archetype changes, and outbound live links (and `AppendColumns` skips `MultipleRowTTests` remap)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/{convert/mod.rs:775-793,import/csv.rs:356,438,530}`
- **State:** fixed (`b8ef4cf3e`).

### F15: Unscoped `{{info:Key}}` silently falls back to `doc.info_sheets[0]` after unpairing/deleting an InfoSheet or cloning an external donor
- **Severity:** `P1`
- **Location:** `crates/chart-core/src/scales/template_hooks.rs:55`, `crates/engine/src/cmd/sheet/clone_family.rs:463-486`
- **State:** fixed (`e6f5b4be3`).

### F16: `table.setSubcolumnMode` (growing `new_k > old_k`) and `table.setXyMode` (changing `x_mode` width) silently shift live-linked columns on refresh (and shrink leaves stale `eliminated_outliers`)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/{subcolumn_mode.rs:106-148,446-465,table_options.rs:344-525}`
- **State:** fixed (`e6f5b4be3`).

### F17: `table.paste` & `table.pasteTranspose` with `propagate_title_header: true` bypass MV header conflict/rename propagation and `AppendColumns` remap
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/cells.rs:980-1040`
- **State:** fixed (`e6f5b4be3`).

### F18: `table.recodeLevels` skips live-link `filter.row_match` (`ColumnEqualsFilter`) and derived-MV `GraphSpec::multivariate` level-order overrides
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/multivariate.rs:241-291`
- **State:** fixed (`e6f5b4be3`).

### F19: `table.setTitles` MV rename propagation (`mv_chain`) skips non-`SelectAndTransform` intermediate transforms, and row-title rename propagation skips `fillSeries` & chained transforms
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/{titles.rs:197-229,615-630,reverse_fill.rs:455-486}`
- **State:** fixed (`e6f5b4be3`).

### F20: `sheet.duplicateFamily` silently strips root `linked_regions` and `floating_notes` (and omits extracted/live-linked child DataSheets) without warning
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs:446-455`
- **State:** fixed (`e6f5b4be3`).

### F21: `table.simulateXy` overwriting an existing `sheet_id` skips live-link checks and dependent analysis/graph remapping
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/simulate.rs:193-204`
- **State:** fixed (`e6f5b4be3`).

### F22: Minor engine/template/merge metadata drift (`fillSeries` `DataColumn` role/metadata refresh, template `point_overrides` cleanup, `project.merge` `axis_link_groups`)
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/reverse_fill.rs`, `crates/format-core/src/archive/mod.rs:630-662`, `crates/engine/src/cmd/project/io.rs:423-444`
- **State:** fixed (`e6f5b4be3`).

### F23: PCA Biplot ignores `VariableColumn::level_order` (swapping group colors on `sortRows`/`reverseRows`) and mislabels `FrozenStale` score points
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/pca_biplot.rs:78-177`
- **State:** fixed (`f4c392957`).

### F24: Estimation plots & unlinked diagnostic plots (ROC, Forest, Volcano, Bland-Altman) ignore `mv_group_column`/`mv_response_column`, `selected_data_sets`, `graph.spec.series`, or Dunnett control after column edits
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/{estimation_plot/{multi_group.rs,paired.rs},roc_forest.rs,volcano_ba.rs}`
- **State:** fixed (`f4c392957`).

### F25: Methods Report stale/wrong group & curve name lookups (ANCOVA `FrozenStale`, parameter contrasts `source_ds: None`, MV `NonlinearRegression` `mv_y_column`/`mv_y_columns` & curve `selected_data_sets`, `PerDatasetConstant` `DS1`)
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/{lib.rs,accounting.rs,describe_groups/anova.rs,describe_regression/{mod.rs,rules.rs}}`
- **State:** fixed (`f4c392957`; XY/Column `PerDatasetConstant` `DS1` format preserved per Decision #1).

### F26: Column/Grouped chart `resolve_series_style` and `build_legend_items` derive color from `col_idx` instead of `s.palette_slot`
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/mod.rs:808-817,1518,1543`
- **State:** fixed (`f4c392957`).

### F27: XY-table `Multivariate` UI modals (`PCA`, `CorrelationMatrix`, `Clustering`, `MultipleImputation`) omit X column at index 0, shifting selected datasets off by one
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/{stats_modals/{analyze_picker.rs,mv_design.rs,helpers.rs},analyze_dialog/build_intent.rs}`
- **State:** fixed (`f8fc9c930`).

### F28: `EditAnalysisParametersState` & `StatParamsIntent` confuse MV/Factorial level indices with table column indices (`control_column` and `selected_pairs`)
- **Severity:** `P1`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/{state_sync.rs,mutations.rs}`, `crates/ui-egui/src/egui_shell/intents/stat_params.rs`
- **State:** fixed (`f8fc9c930`).

### F29: Non-modal `FormulaBar` and `mv_formula` Trailing Studio cache stale column indices/titles and recode drafts across table edits
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/{grid_view/formula_bar.rs,egui_shell/trailing_studio/mv_formula.rs}`
- **State:** fixed (`f8fc9c930`).

### F30: `ConstantHookPickerState` mislabels MV/curve-indexed scalars as table column names and emits unexpanded/unremapped `{{col:...}}` tokens
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/results_hooks.rs:425,536-577`
- **State:** fixed (`f8fc9c930`).

### F31: Fit Parameters modal `[Compare]` tab ignores `spec.level_numbering` on MV tables
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/compare.rs:76-119`
- **State:** fixed (`f8fc9c930`).

### F32: Minor UI stale state across cohort/column/level changes (MV KM cohort change, `factorial_question` `level_numbering`, `bubble_plot` `x_level_order_override`)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/{stats_modals/{model_formula.rs,factorial_question.rs},graph_modals/bubble_plot.rs}`
- **State:** fixed (`f8fc9c930`).

### F33: Pivoted MV→Grouped `SelectAndTransform` `two_way_anova` `preselected_pairs` still shifts on `row_factor` `table.reorderLevels` (live regression of prior `2026-12-28` `F26`)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs` (`remap_pivot_dataset_order`)
- **State:** fixed (`b8ef4cf3e`).

### F34: `spec_build.rs:475` validates `selected_data_sets` against `column_count()` instead of `1 + column_count()` for XY `Multivariate`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/spec_build.rs:475`
- **State:** fixed (`03881e3a3`).

### F35: `sheet.applyPipeline` fails to rebind unindexed per-dataset result hooks (`clear_results: true` clears `scalars` before `renumber_result_quotes`), skips `ResultSheet`-primary/cross-sheet graph remapping & `LayoutItem::LiveTable` remapping, seeds row-delete warnings from target titles, and (`project.merge` too) omits `unresolved-info` sentinel when imported doc has no `InfoSheet`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/sheet/apply_pipeline.rs:514-534,671-677,787,914,976-984`, `crates/engine/src/cmd/project/io.rs:450`
- **State:** fixed (`97122b950`; verified `project/io.rs:493-500` already had bidirectional `unresolved-info` pinning).

### F36: `table.setCell` fast path (`SingleCellDelta`) skips snapshotting `graph_sheets`/`layout_sheets`, leaving remapped `EmbeddedResultTable`/`LiveTable` `selected_rows` corrupted after `edit.undo`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/cells.rs:161-214`, `crates/engine/src/lib.rs:1110-1318`
- **State:** fixed (`7f4ff7c57`).

### F37: XY `Ancova` remaps/poisons unused MV-only default fields (`response_column: 0, group_column: 1, covariate_columns: [2]`), failing 2-Y XY `applyPipeline`/`convertArchetype` and poisoning on `deleteColumns`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/{remap_analysis.rs:703-706,remap_delete_col.rs:789-791}`
- **State:** fixed (`97122b950`).

### F38: Archetype-changing `table.importCsv { replace: true }` / `table.convertArchetype` leaves stale `ComparisonBracket`s & `ModelEquation`s when `!plan.keeps_comparison_brackets()`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/{mod.rs:941-953,remap_graph.rs:321-323}`
- **State:** fixed (`97122b950`).

### F39: `NonlinearRegression` with `parameter_contrasts: VsControl` succeeds as `UpToDate` leaking `"Control dataset 1026 excluded"` when `control_dataset_index` is poisoned (`>= POISON_COL_SENTINEL`) by `table.deleteColumns`
- **Severity:** `P1`
- **Location:** `crates/fit/src/result/nonlinear.rs:49-77,124-130,509-511`
- **State:** fixed (`b7c09b56b`).

### F40: `MultipleRowTTests` on `Column`/`MultipleVariables` with explicit `selected_data_sets` silently drops deleted columns (`filter_map_cols`) instead of poisoning, shifting `mid = len / 2` across Group A / Group B
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_delete_col.rs:834-840`
- **State:** fixed (`97122b950`).

### F41: Multi-column `table.paste`/`pasteTranspose` `AppendColumns` scrambles `LiveTable::selected_cols` on multi-subcolumn tables, and column-expanding `paste`/`pasteTranspose`/`importCsv`/`pasteLink`/`relinkSource`/live-link refresh in non-`AppendColumns` modes fail to lock unselected `MultipleRowTTests`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/{cells.rs:1066-1075,import/{csv.rs:536,paste_link.rs:638-641,relink.rs:365}}`, `crates/engine/src/dag/recalc.rs:332`
- **State:** fixed (`7f4ff7c57` + `97122b950`; odd `paired: true` `Overwrite` preserves pre-existing `audit_7` by failing `BadInput` rather than shifting `mid`).

### F42: `table.setSubcolumnMode` and `sheet.clonePipeline` (`override_replicates`/`override_subcolumn_mode`) never remap `LayoutItem::LiveTable::selected_cols` when `old_k != new_k`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/subcolumn_mode.rs:435-485`, `crates/engine/src/cmd/sheet/clone_family.rs`
- **State:** fixed (`7f4ff7c57`).

### F43: Monte Carlo MV group tracking misreads curve-indexed `selected_data_sets` when `!mv_group_columns.is_empty()`, omits `FactorialAnova`/`Ancova` from scratch `level_numbering` pinning, and returns `None` for unindexed tracked scalars (falling back to another group when group 0 drops out)
- **Severity:** `P1`
- **Location:** `crates/monte-carlo/src/chain.rs:236-247,418-441,484-540`
- **State:** fixed (`b7c09b56b`).

### F44: Excluded-boundary `NormalizeAnchor::{FirstRow,LastRow}` & `RowRangeMean` silent fallbacks, poisoned `Normalize`/`RemoveBaseline` raw sentinel (`1026`), and `error_context.rs` mismatches (`nnt_treatment_row`/`nnt_outcome_column`, XY `Multivariate` `1 + column_count()`, MV `FactorialAnova` `all_pairs_factor`) + `wf29` default categorical baseline regression
- **Severity:** `P1`
- **Location:** `crates/transform/src/ops/normalize_baseline.rs:245,277-299,656-668,757`, `crates/engine/src/dag/error_context.rs:97-112,189-190,429-439,804-815`
- **State:** fixed (`b7c09b56b`; `F44b` hard-fail vs warning-on-fallback for `FirstRow`/`LastRow` pinned by `aud04_36` logged as Decision #4 with strict `#[should_panic(expected = "F44b")]` tripwire).

### F45: `methods-report` misses XY `Multivariate` `X=0` indexing in `accounting.rs`/`lib.rs`, drops multi-Y `__cb_y_<slot>` names in `dataset_or_curve_label`, and mislabels 2-way `FactorialAnova` (`three_way: false`) factors as 3-way when `three_way_grouping` is attached
- **Severity:** `P1`
- **Location:** `crates/methods-report/src/{accounting.rs:206-294,lib.rs:483-492,1113-1166,describe_groups/factorial.rs:298,425}`
- **State:** fixed (`c3af7afcd`).

### F46: Estimation plot `count_ds_groups` ignores `graph.spec.series`, Cumming `cumming_col_indices` skips `series` on linked `TwoGroupComparison` and `.unwrap_or(0)` silently rebinds control to `groups[0]` when Dunnett control drops to `n < 2`; sibling diagnostic plots (`gap_statistic.rs`, `volcano_ba.rs`) and 5 `chart-core` `palette_slot` paths (`annotations.rs`, `xy/series.rs`, `histogram.rs`, `fit_summary.rs`, `survival.rs`)
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/{estimation_plot/{mod.rs:58-95,multi_group.rs:752-769,1102},gap_statistic.rs:290-291,volcano_ba.rs:942-943,1257-1290}`, `crates/chart-core/src/{scales/annotations.rs:159-160,xy/series.rs:577,histogram.rs:192-261,fit_summary.rs:438,survival_cat/survival.rs:337}`
- **State:** fixed (`c3af7afcd`).

### F47: UI stale-state siblings (`fit_modal/compare.rs` + `model_data.rs` MV Y-col `level_numbering`, `modals.rs` `SelectRetargetSource` bypassing `select_target`, `state_sync.rs`/`model_formula.rs`/`factorial_question.rs` level-indexed multiplicity edge cases, `formula_bar.rs`/`mv_formula.rs`/`text_fields.rs` duplicate-title ambiguity + `target_title_edited` + `fa_sec13` `unfocused Tab` regression)
- **Severity:** `P1`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/state_sync.rs:318`, `crates/ui-egui/src/{egui_shell/{fit_modal/{compare.rs,model_data.rs},intents/executors/modals.rs,stats_modals/{model_formula.rs,factorial_question.rs},trailing_studio/mv_formula.rs},grid_view/formula_bar.rs,interaction/text_fields.rs}`
- **State:** fixed (`a629e7876`).

### F48: `table.sortRows` and `table.reverseRows` fail to pin `GraphSpec::multivariate` `x_level_order_override` and categorical color `level_order_override` from `EntryOrder`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/{sort_rows.rs,reverse_fill.rs}`
- **State:** fixed (`7f4ff7c57`).

### F49: `doc/src/remap.rs` omits `rs.analyzable_data.floating_notes`, `remap_rows.rs` skips `ComparisonBracket` with `cells: None`, revivable `oob_index()` in `BlandAltman::xy_y_column` & `remap_results::moved_number`, and 0-based labels in `remap_analysis.rs`/`remap_rows.rs`
- **Severity:** `P2`
- **Location:** `crates/doc/src/remap.rs:382-389`, `crates/engine/src/cmd/table/convert/{remap_rows.rs:124,321-367,remap_delete_col.rs:766,remap_results.rs:33,remap_analysis.rs:56}`
- **State:** fixed (`97122b950`).

### F50: `sheet.applyPipeline` corrupts `LayoutItem::LiveTable` selections targeting `Transform` result sheets (ignores `tab_id` & wiped donor `tabs`/`analyzable_data` subcol widths)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/sheet/apply_pipeline.rs:586-589,974,1013-1016`, `crates/engine/src/cmd/table/convert/{remap_graph.rs:591,656-668,remap_rows.rs:243-256}`
- **State:** fixed (`2d9cc17cb`).

### F51: `RemoveBaseline` silently blanks/re-fits baselines on cleared/excluded cells (`ColumnsRowWise`, `RowRangeMean` per-column, `PairedEveryOtherColumn`, `FirstAndLastLinear`, `OlsLinearWithX`) and does not guard `FirstAndLastLinear`/`OlsLinearWithX` on row edits
- **Severity:** `P1`
- **Location:** `crates/transform/src/ops/normalize_baseline/{mod.rs,baseline.rs}`, `crates/engine/src/cmd/table/convert/remap_rows.rs:285-320`
- **State:** fixed (`2d9cc17cb` + `a5f1843f1`).

### F52: `map_grouped_bracket_group_for_row_edit` mis-maps subsetted 2-way Grouped `FactorialAnova` (`selected_data_sets`) and unguarded `Standard`-mode simple-effect brackets (`idx >= old_rows`)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_rows.rs:323-363,430-436`
- **State:** fixed (`2d9cc17cb`).

### F53: `table.convertArchetype` leaves stale `ComparisonBracket`s & `ModelEquation`s when `!plan.keeps_comparison_brackets() && !plan.all_unmappable()` (`XY -> Column`, `Column -> XY`, `Grouped(rep>=2) -> Column`)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_graph.rs:322-326`
- **State:** fixed (`2d9cc17cb`; `XY -> Column` incompatible fit `ModelEquation` round-trip preserved per `session_invariant_fuzzer.rs:633`).

### F54: Appending/inserting a 2nd column on a 1-col `Xy` table flips default `BlandAltman` (`xy_compare_x_vs_y: None`) from `X vs Y1` to `Y1 vs Y2`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:975-990,1019-1028`
- **State:** fixed (`2d9cc17cb`).

### F55: `methods-report` exclusion audit (`doc::result::scope`) mis-indexes XY `Multivariate` (`X=0, Y_i=i+1`)
- **Severity:** `P1`
- **Location:** `crates/doc/src/result/scope.rs:202-214,304-308`, `crates/methods-report/src/accounting.rs:547,610`
- **State:** fixed (`beac5f2f9`).

### F56: Monte Carlo `active_mv_factorial_numberings` filters `included_count > 0` unlike `stats-anova::factorial_level_numbering`
- **Severity:** `P2`
- **Location:** `crates/monte-carlo/src/chain.rs:599`
- **State:** fixed (`a5f1843f1`).

### F57: `contingency.rs` (`series_pattern_or_palette`, `series_color_or_palette`) ignores `series.palette_slot`
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/survival_cat/contingency.rs:362-382`
- **State:** fixed (`beac5f2f9`).

### F58: `KaplanMeier` on `Survival` tables ignores `control_column` & `selected_pairs` (including poisoned `1025` after column delete) when active cohorts drop to `<= 2`
- **Severity:** `P1`
- **Location:** `crates/stats-survival/src/survival/sheet/{mod.rs:245-285,343-383,km_sheet.rs:733-848}`
- **State:** fixed (`a5f1843f1`).

### F59: `GLM`/`CoxPH` (`formula_design.rs`) drop excluded cells before `ordered_levels_with` (flipping reference level & Logistic binary `0/1` polarity), and `table.deleteRows`/`table.insertRows`/`table.paste(InsertRows)` fail to pin MV `EntryOrder -> Explicit`
- **Severity:** `P1`
- **Location:** `crates/stats-core/src/formula_design.rs:733-786,885-918`, `crates/engine/src/group_refs.rs`, `crates/engine/src/cmd/table/{delete_rows_cols.rs:170-198,structure.rs:771-824,cells.rs:1087-1091}`
- **State:** fixed (`ba81cc6e5` + `a5f1843f1`; `F59d` persisted group-order/polarity pinning for MV `TwoGroupComparison`/`CMH`/Logistic across `setCategoricalOrder`/`FrequencyDescending`/`Alphabetical` logged as Decision #5).

### F60: Run-blocked `OneWayAnova(RepeatedMeasures)` on `GroupedTable` shifts baseline condition (`ref_cond = 0`) on `table.insertColumn(0)` and ignores `selected_pairs` in `compare_contrast_family`
- **Severity:** `P1`
- **Location:** `crates/stats-anova/src/{sheet/one_way/rm.rs:346-795,posthoc/families.rs:550-585}`, `crates/engine/src/cmd/table/convert/remap_analysis.rs:344-366`
- **State:** fixed (`2d9cc17cb` + `a5f1843f1`).

### F61: Cumming multi-group `EstimationPlot` hijacks a newly inserted `Categorical` column on MV `OneWayAnova` and ignores `graph.spec.series` on `Column`/`Grouped` `OneWayAnova` without `control_column`
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/cumming_data.rs:172-270,554-560`
- **State:** fixed (`beac5f2f9`).

### F62: `Contingency` NNT (`nnt_treatment_row` / `nnt_outcome_column`) passes raw indices untranslated into compacted 2×2 `reduced.counts` (flipping/spurious-failing on insert/exclude) and skips implicit default `0` on sort/reverse
- **Severity:** `P1`
- **Location:** `crates/stats-categorical/src/categorical/{sheet.rs:312-536,types.rs:91-116,ratios_nnt.rs:953-970}`, `crates/engine/src/cmd/table/convert/{remap_rows.rs:828-841,remap_analysis.rs:861-865}`
- **State:** fixed (`f84e1a2ba` + `e1674b669`).

### F63: `Normalize` (`FirstRow`/`LastRow`) unguarded on sort/reverse/insert/append, `RemoveBaseline` `boundary_baseline_window_broken` bypassed on overlapping windows & non-blank `InsertRows`/`AppendRows`, multi-col `ColumnsRowWise`/`ColumnsMean` drops excluded baseline col, and multi-col `FirstAndLastLinear` swallows excluded-window errors
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_rows.rs:277-395`, `crates/engine/src/cmd/table/cells.rs:1066-1071`, `crates/transform/src/ops/{normalize_baseline.rs,normalize_baseline_helpers.rs}`
- **State:** fixed (`3fd4635bc` + `f84e1a2ba` + `e1674b669`).

### F64: `table.convertArchetype(MultipleVariables -> Xy)` silently rebinds `ModelEquation` curve `1 -> 0` and drops curve `0` (regression from `2d9cc17cb` `F53`)
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_graph.rs:421-457`
- **State:** fixed (`e1674b669`).

### F65: 2-way `Standard` Grouped `B within A` simple-effect brackets (`cells: None`) mis-rebind on `deleteRows`/`sortRows`/`reverseRows`, Grouped run-blocked `OneWayAnova(RepeatedMeasures)` deletes col 0 without poisoning, and `F54` unit test passes without fix
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/{remap_rows.rs:418-429,remap_delete_col.rs:590-645,845,tests.rs:1170-1193}`
- **State:** fixed (`e1674b669`).

### F66: `table.importCsv` / `table.pasteLink` `insert_rows` skip MV `EntryOrder` pinning and `table.reverseRows` skips text-only MV columns
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/{import/{csv.rs:548-550,paste_link.rs:639-641},reverse_fill.rs:233-247}`
- **State:** fixed (`3fd4635bc` + `e1674b669`).

### F67: 2-group linked `OneWayAnova` on `MultipleVariables` is hijacked by an inserted `Categorical` column in Gardner–Altman `EstimationPlot`
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/{two_group.rs:647-707,paired.rs:297-315}`
- **State:** fixed (`f663fdb35`).

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class table-edits
Started / deadline / ended: 2026-12-29 22:45:46 CET / 2026-12-30 02:45:46 CET / 2026-12-30 02:20 CET
Result: Closed all prior table-edits gaps (F14 named errors, templates, merged projects, duplicated families, page layouts, Monte Carlo, all 33 AnalysisKind + 8 TransformAnalysisSpec variants, R34.8 edits, charts, methods reports, and UI modals/formula bar), fixing 67 verified findings (49 P1, 15 P2, 3 P3) across 17 crates with 105 passing guard tests and 15/15 xtask gates; only 5 narrow maintainer decisions remain before upgrading table-edits from partial to guarded.
Guard: crates/engine/tests/core_suite/table_edit_invariants/ (+ table_edit_invariants_decisions.rs, group_references.rs) · 105 tests (88 table_edit_invariants + 17 group_references; plus companion unit/suite tests across 14 crates) · 29.46s
Proof on old code: 7 of 7 known bugs caught (2b4a344b1: 4 passed, 13 failed in 19.11s -> CB-1640, CB-1641, CB-1642, CB-1643; a15b25938: 4 passed, 13 failed in 19.00s -> CB-2106, CB-2107, CB-2118) · missed: none
Found today: 67 (49 P1, 15 P2, 3 P3) · fixed 67 (5 narrow pre-existing-test/schema sub-cases preserved untouched for maintainer sign-off) · left 0 unaddressed (5 maintainer decisions: F25/12e, F4b, F7b, F44b, F59d; 3 guarded by strict #[should_panic] tripwires)
Blind search: 4 independent blind searches (initial scouts found F1-F34; Round-2 #294 found 10 new violations -> fixed in F35-F49; Round-3 #318 found 6 violations -> fixed in F50-F61 except F59d Decision #5; Round-4 #335 found 5 violations -> fixed in F62-F66 except F44b Decision #4) plus 5 independent diff reviews (#292, #293, #316, #336, #354) — all concrete non-decision findings fixed and guarded.
Checks: cargo fmt --all -- --check (PASS); 17-crate cargo clippy --all-targets -- -D warnings (PASS, 0 warnings); table_edit_invariants group_references (105/105 PASS, 29.46s); PROPTEST_CASES=256 session_invariant_fuzzer (5/5 PASS, 5.95s); curvebook-engine (--lib 213/213, core_suite 778/778 PASS); curvebook-stats-categorical (11/11 + 37/37 PASS); 14 core/stats/fit/chart/format/ui-state crates (2,113/2,113 PASS); curvebook-ui-egui (--lib 667/667, human_wf_suite 123/123 PASS; ui_shell_suite 920/920 PASS on dd82c6cc7 with identical UI code, 1 unrelated pre-existing import_fidelity_plate proptest seed on ae01c0ca3); curvebook (--lib 180/180, desktop_suite 135/135 PASS); all 15/15 xtask gates PASS (licenses [no local cargo-deny], layers, status [no --features docs-site], cleanroom, brands, secrets, telemetry, commands --check, schemas --check, i18n-report, assets, design-tokens, citations, version, screenshots --check). Not run: untouched crates outside the 17 affected crates (hosted CI covers full workspace).
Pull request: https://github.com/HauserGroup/curvebook/pull/750 (draft)
Decisions for you: 1. F25/12e: Print dataset names ("A = -6") instead of "DS1 = -6" for XY/Column PerDatasetConstant in methods reports (updates curve_fitting_and_regression.rs:951)? 2. F4b: Fail naming deleted columns on OneWayAnova control/pair/selection and NormalizeAnchor::Hooked instead of legacy clamping/dropping (updates table_structure_edits.rs:237,239-241,247)? 3. F7b: Preserve Pca pcr_outcome_column Some(0) -> Some(0) (0 = X) on XY -> MultipleVariables conversion instead of Some(1) (updates data_qol_workflows.rs:363)? 4. F44b: Hard-fail NormalizeAnchor::{FirstRow,LastRow} when the boundary row is excluded instead of scanning to the next active row with an explicit warning (updates normalize_baseline_tests.rs:102-110)? 5. F59d: Persist pinned group-A/group-B and binary 0/1 level order in AnalysisSpec (schema addition) for MV TwoGroupComparison, CochranMantelHaenszel, and Logistic text outcomes across setCategoricalOrder / FrequencyDescending / Alphabetical recodes, or let setCategoricalOrder intentionally reorder them?
Not done: table-edits stays partial in docs/audit/classes.md pending Decisions 1-5; implementing your choices upgrades it to guarded and marks PR #750 ready for review.
Next class: degenerate-data
```
