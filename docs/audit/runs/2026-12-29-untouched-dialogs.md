# 2026-12-29 · untouched-dialogs

**Now:** complete (step 6 of 6) · ended 14:00 · deadline 17:42
**So far:** guard proven (5 of 5 known bugs: `CB-2064`, `CB-2076`, `CB-2077`, `CB-2085`, `CB-2086`) · 51 found (`20 P1`, `30 P2`, `1 P3`), 50 fixed, 1 left (`F9`, Decision #1) · `classes.md` marked `guarded` · draft PR #738
**Decisions for you:** 1. When opening `Change Data Analyzed…` on a result sheet in a project with >=2 compatible tables, should it keep pre-selecting another compatible table (fast retarget UX asserted by `AUD-09-49(2)` in `crates/ui-egui/src/dialogs_canvas/tests.rs:514-518`), or pre-select the current `source_sheet_id` so untouched OK is a no-op? (`F9`)

## Log
- 10:42 Started (`2026-12-29T10:42:47+01:00`, deadline `2026-12-29T17:42:47+01:00`, 7 hours).
- 10:42 `origin/main` is `842b76c2d` (`Tidy Statistical Philosophy Wave 4 roadmap and scope docs (R33) (#725)`). CI run `52488332707` on `main` is `success` (`Cross-OS figure export parity` run `52492882556` in progress).
- 10:42 Open `bugfix/run-*` PRs: 0 (class `next` resolves to `untouched-dialogs`).
- 10:42 Created worktree `.cb-worktrees/run-2026-12-29` on branch `bugfix/run-2026-12-29-untouched-dialogs` from `origin/main`.
- 10:45 Launched 4 workers (`stats-guard`, `fit-transform-guard`, `layout-guard`, `prover`) plus `monitor` across isolated lane/proof worktrees.
- 11:07 `prover` finished Phase 1: traced all 5 known bugs (`CB-2064` on `24eb26a5b`, `CB-2076`/`CB-2077` on `8e09269b4`, `CB-2085`/`CB-2086` on `350d33f6c`), sent API compatibility notes to guard builders, and pre-warmed `ui_shell_suite` in all 3 detached proof worktrees (`146s`, `148s`, `160s`, all exit 0).
- 11:12 `fit-transform-guard` committed `untouched_dialogs_fit_transform` (`f31b94f3d`, 14 tests / 170 non-default specs / 510 headless egui round-trips across `en` OK, `en` Cancel, `de` OK; clippy 0 warnings; `cargo test` gave 8 passed, 6 failed in `20.56s`). Verified 3 real bugs on today's code: F1 (`Math` tab switch wipes `pharmacology_preset`), F2 (`RemoveBaseline` confirm drops `baseline_kind` / mutates `baseline_columns`), F3 (`ExtractAndRearrange` confirm mutates `selected_data_sets`). Dispatched `prover` to prove `f31b94f3d` on `350d33f6c` (`CB-2085`, `CB-2086`).
- 11:13 `layout-guard` committed `untouched_dialogs_layout` (`e4e8b2277`, 16 tests covering Page Layout, Format Graph/Axes, Graph Modals, App & Workspace dialogs across `en`/`de`; clippy 0 warnings; `cargo test` gave 10 passed, 6 failed in `10.34s`). Verified 6 real failures on today's code: F4 (`ChangeGraphType` overwrites 5 `DiagnosticPlotKind`s and mutates Histogram title/style), F5 (`PairwiseComparisons` sets `compact_letter_display.offset_pt` to `6.0`), F6 (`FormatSelectedPoints` fails to load overrides & disables OK), F7 (`FormatImage` blur rounds `>2`-decimal widths via `LocalizedNumericStepper`), F8 (`DecimalFormat` wipes mixed per-column `display_decimals`), F9 (`ChangeDataAnalyzed` pre-selects another table and retargets on untouched OK). Queued `prover` to prove `e4e8b2277` on `24eb26a5b` (`CB-2064`).
- 11:20 `stats-guard` committed `untouched_dialogs_stats` (`7e6b12cca`, 15 tests / 145 unique non-default specs / 274 headless egui round-trips across all 30 owned `AnalysisKind` variants incl. Power Studio & scroll-inclusive focus/blur in `en`/`de`; clippy 0 warnings; `cargo test` gave 15 passed, 0 failed in `30.01s`). Queued `prover` to prove `7e6b12cca` on `8e09269b4` (`CB-2076`, `CB-2077`). Step 2 complete; Step 3 proofs running.
- 11:30 Step 3 proof complete (`prover`): **5 of 5 known bugs CAUGHT** (zero assertion changes; minimal compiler-only removals of post-commit struct fields):
  - `24eb26a5b` (`untouched_dialogs_layout`, `9 passed; 7 failed` in `8.97s`): **`CB-2064` CAUGHT** (9/9 `PageLayoutComposer` cases incl. 6 seeded cases in `en`/`de`: `$.protrusion_grid: REMOVED`, `$.shared_legend: REMOVED`, `$.grid_template: null -> [1,2]`). Bonus catch: `ChangeGraphType` `grouped_arrangement: "Separated" -> "Interleaved"`.
  - `8e09269b4` (`untouched_dialogs_stats`, `9 passed; 6 failed` in `9.68s`): **`CB-2076` CAUGHT** (8 `DetectableEffect` cases across `en`/`de`: `MeanDiffAndSd`, `PairedDiff`, `GroupMeansAndSd`, `RegressionSlope` dropped to `"Unspecified"`), **`CB-2077` CAUGHT** (`power_paired_t_mean_diff_no_corr_saved`: `power.stage.3` disabled on untouched saved spec).
  - `350d33f6c` (`untouched_dialogs_fit_transform`, `8 passed; 6 failed` in `34.08s`, `tx-math` jumps 5 -> 14 failures): **`CB-2085` CAUGHT** (9 cases incl. 3 seeded in `en`/`de`: `$.kind.Transform.Math.zero_x_substitute: removed`), **`CB-2086` CAUGHT** (`math_y_add_5e-13`: `intercept: 5e-13 -> 0.0`, `math_y_mul_subnormal_5e-324`: `modal.ok` disabled with `Invalid numeric constant 'inf'.`).
  - Also pre-warmed main build folder `/tmp/cb-run-2026-12-29` (`4m 19s`, exit 0). Integrated all 3 guards into `.cb-worktrees/run-2026-12-29` (`c162d0af7`), pushed branch, and opened draft PR [#738](https://github.com/HauserGroup/curvebook/pull/738).
- 11:48 `fit-transform-guard` completed Step 4 (`4cdf4f97f`, cherry-picked as `ee68a02ef`): fixed **F1**, **F2**, and **F3** at the shared cause (`SyncedTransformEditBaseline` across all `commit_edit_transform_draft_if_needed` branches + pure UI tab state in `transform_values.rs`), expanded guard with scroll-inclusive focus+blur (`en`/`de` with `137.125`, `1/3`, `1e-9`, `5e-13`, `5e-324`), Apply+OK+re-open, and 6 cross-open leak checks -> `untouched_dialogs_fit_transform` **18 passed, 0 failed** (`14.71s`), `curvebook-ui-egui --lib` **636 passed, 0 failed**, `stats_and_fit_modals` 59/59, `fit_constraints_and_layout` 3/3, `dialog_hygiene` 23/23 (1 ignored), `cargo clippy --all-targets -- -D warnings` 0 warnings.
- 11:53 `stats-guard` completed Step 4 deep adversarial sweep (`39c968433`, cherry-picked as `34c1c4a27`): discovered 4 real bugs on `main` (proved red-first, now fixed & green): **F10** (`Multivariate::Pca` `CumulativeVariancePercent` `< 1%` blocked OK), **F11** (`CurveCalculus::SmoothLowess` `span < 0.05` blocked OK), **F12** (`LinearRegression` Range validation falsely rejected `extend_line_to_x_intercept` + `x_range_filter` + omitted `plot_x_min`), and **F13** (cancel+reopen & direct sheet-switch state leak permanently disabled `modal.ok` in `stat_anova_modal` and leaked transient errors/spinners across `stats_modals` & `power_studio`, fixed at shared cause with monotonic `open_session_seq` on `EditAnalysisParametersState`). Expanded `untouched_dialogs_stats` to 20 tests -> **20 passed, 0 failed** (`31.22s`), `stats_and_fit_modals` 59/59, `stats_modals_option_effectivity` 3/3, `three_way_anova_ui` 4/4, `power_wizard_inputs` 7/7, `rm_sphericity_and_reduction_ui` 3/3, `dialog_hygiene` 23/23 (1 ignored), `curvebook-ui-state` 92/92, `curvebook-ui-egui --lib` 635/635, clippy 0 warnings.
- 11:55 `layout-guard` completed Step 4 (`c0fc3044d`, cherry-picked as `bc149da14`): fixed **F4** (5 `DiagnosticPlotKind`s + Histogram title/display_style + newly spotted untouched `Contingency` Interleaved/Separated downgrade to `Grouped`), **F5** (`PairwiseComparisons` `offset_pt: None` preserved on untouched confirm & partial edits), **F6** (`FormatSelectedPoints` seeds unanimous overrides & diff-commits), **F7** (`LocalizedNumericStepper` + `unit_spinners` never commit rounded display text on unedited blur/unit-click), and **F8** (`DecimalFormat` preserves mixed per-column decimals across all 7 DataTable archetypes). Audited **F9** (`ChangeDataAnalyzed`): confirmed existing test `aud09_49` (`crates/ui-egui/src/dialogs_canvas/tests.rs:514-518`) explicitly asserts pre-selecting `!= current_source_id`; kept untouched, added strict expected-failure tripwire `change_data_analyzed_two_tables_f9_expected_failure` (`#[should_panic(expected = "F9")]`), and logged Decision #1. Expanded `untouched_dialogs_layout` to 19 tests (high-precision focus+blur across 11 modals/inspectors + cross-open leaks across 10 modals) -> **19 passed, 0 failed** (`9.18s`), `graph_and_app_modals` 86/86, `dialogs_canvas` 14/14, `dialog_hygiene` 23/23 (1 ignored), `welcome_and_nav` 31/31, `grid_interactions` 59/59, `curvebook-ui-egui --lib` 635/635, `curvebook-ui-state` 92/92, `curvebook-engine --lib` 161/161, clippy 0 warnings.
- 12:00 `fit-transform-guard` completed the F13 shared-cause audit (`8f33c484b`, cherry-picked as `55288722f`): found **F14** (red-first: 19/30 probes failed — Escape/`close_active_modal` and direct same-sheet `ui.editParams.open` leaked stale drafts/errors across `fit_modal` and all 8 `transform_modals`, permanently disabling `modal.ok` on 7/8 transform modals and causing `ExtractAndRearrange` to commit a cancelled checkbox toggle on untouched reopen+OK). Fixed at shared cause via `open_session_seq` in `fit_modal/{mod.rs,helpers.rs}` and `transform_modals/{state.rs,mod.rs}` -> `untouched_dialogs_fit_transform` **19 passed, 0 failed** (`13.62s`), `curvebook-ui-egui --lib` 636/636, clippy 0 warnings. Moving to Step 5: launching fresh `reviewer`, two blind searchers (`blind-searcher`, `blind-searcher-2`), and combined branch verification.
- 12:11 `prover` completed combined branch verification on `b2143b191`: `untouched_dialogs_` **58 passed, 0 failed** (`34.84s`), `curvebook-ui-state` **92/92**, `curvebook-ui-egui --lib` **636/636**, `curvebook-engine --lib` **161/161**, `cargo clippy --tests -- -D warnings` 0 warnings, and all 18 local `xtask` policy/layers/fmt/i18n/schemas/citations checks passed (only `actionlint`/`shellcheck`/`cargo-deny` unavailable locally).
- 12:17 Step 5 `reviewer` (#33), `blind-searcher` (#35), and `blind-searcher-2` (#32) completed:
  - `reviewer` flagged 8 issues (incl. P1 regressions: `TransformValues` standard edit stacking hidden `pharmacology_preset`, `PairwiseComparisons`/`ChangeGraphType` Apply-then-revert stale baseline, cross-modal `stats_modals.numeric_field_errors` leak; plus `ChangeGraphType` diagnostic card clickability, `FormatSelectedPoints` fallback/clear gaps, `LocalizedNumericStepper` reopen leak, and 7 mismatched widget IDs in `untouched_dialogs_layout/adversarial.rs`).
  - `blind-searcher` flagged 12 groups across analysis/fit/transform/power modals (incl. `TwoGroupSpec.equivalence.reason` trimming, `SimpleLogistic` focus/blur mutation, `RandomizeGroups`/`RandomSampleRows` seed error leak, `LinearRegression` `Some((None, None))` normalization, `PowerStudio` already-selected family radio & pilot-mode toggle-back wipes, MV KM `mv_group_columns`, MV `NonlinearFit` contrasts, ANOVA/Factorial sphericity/3-way banners, collapsed/inactive-tab stuck errors, mid-session locale switch, and toggle-back value resets).
  - `blind-searcher-2` flagged 11 groups across graph/layout/inspector/app dialogs (independently hitting F9 plus `PairwiseComparisons` missing CLD `result_sheet_id`, `BubblePlot` `multivariate: None` mutation, Graph Inspector `Minor Ticks` blur `0 -> 8`, Page Layout panel `W`/`H` blur clamp, ResultSheet `DecimalFormat` no-op & `PValueFormat::Custom` threshold drop, global `scrub_unit_invalid_err` leak, unconditional no-op commits, and toggle-back/reopen leaks).
  - Dispatched 4 disjoint parallel fixers (`fit-transform-guard`, `stats-guard`, `layout-guard`, `studio-fixer`) to reproduce every reported gap red-first, extend the guards, and fix all confirmed issues.
- 12:27 `fit-transform-guard` completed Step 5 fixes (`6bb4c3afa`, cherry-picked as `0996604aa`): fixed 5/5 red-first confirmed issues — F1 regression (`#33 #1`: Standard X/Y edits in `TransformValues` now clear hidden `pharmacology_preset` while tab-visit stays view-only), **F15** (`#35 #6b`: MV curves in `fit_modal` Parameter Contrasts), **F16** (`#35 #8`: mid-session locale decimal-separator switch on Transform dialogs), **F17** (`#35 #11`: non-MV extract-flag `SelectAndTransform` routing), and **F18** (`#35 #9e`: `fit_modal` Constant constraint toggle-back memory). Verification: `untouched_dialogs_fit_transform` **24 passed, 0 failed** (`13.10s`), `curvebook-ui-egui --lib` 636/636, `stats_and_fit_modals` 59/59, `fit_constraints_and_layout` 3/3, `dialog_hygiene` 23/23 (1 ignored), clippy 0 warnings.
- 12:40 `stats-guard` completed Step 5 fixes (`43681de35`, cherry-picked as `e8f8bb85b`): fixed 9 red-first confirmed finding groups (**F19**–**F27** across `TwoGroup` `equivalence.reason`, `SimpleLogistic` focus/blur, R9 `RandomizeGroups`/`RandomSampleRows` + standalone `PowerStudio` reopen leaks, `LinearRegression` `x_range_filter: Some((None, None))`, `PowerStudio` same-family click & Pilot/Direct toggle-back, MV KM `mv_group_columns` / ANOVA & Factorial sphericity/3-way banners, off-tab/collapsed stuck validation errors, `LinearRegression` mid-session locale switch, and toggle-back memory / Factorial Data-tab lock). Verification: `untouched_dialogs_stats` **26 passed, 0 failed** (`31.01s`), `curvebook-ui-state` 92/92, `curvebook-ui-egui --lib` 636/636, clippy 0 warnings.
- 12:41 `studio-fixer` completed Step 5 fixes (`826e3f094`, cherry-picked as `f7ee303ef`): fixed 8/8 red-first confirmed finding groups (**F28**–**F35** across Graph Inspector `Minor Ticks` blur, Page Layout panel `W`/`H` blur, ResultSheet `DecimalFormat` no-op & `PValueFormat::Custom` threshold [extracting `app_modals/decimal_format.rs`, cutting `shell_actions.rs` 1,197 -> 837 LOC], `clear_all_stepping()` 5 missing spinners, `ReorderSheets`/`RenameSheet` no-op commits, wrong/clamped display states in Table/PageLayout/ExportFigure/GraphInspector, toggle-away/back value retention across Export/Print/PageLayout/GraphInspector/ImportWizard, and `ImportReshape`/`ExportPptx`/`ExportDocx` reopen draft leaks). Verification: `untouched_dialogs_layout` **29 passed, 0 failed** (`9.11s`), `graph_and_app_modals` 86/86, `studio_and_footer` 60/60, `curvebook-ui-state` 93/93, `curvebook-ui-egui --lib` 637/637, clippy 0 warnings.
- 12:49 `layout-guard` completed Step 5 fixes (`9064596b8`, cherry-picked as `91db8db92`): fixed 10/10 red-first confirmed items (28/28 red failures -> 100% green) — regressions/gaps in F4/F5/F6/F7 (`Apply -> revert -> OK` baseline re-sync, diagnostic parent card clickability, `FormatSelectedPoints` brushed fallback seeding + `Value::Null` clear + `0.0 pt` border, `LocalizedNumericStepper` same-target reopen leak + `unit_spinners` unit badge, and 7 fixed widget IDs / strict click assertions in `adversarial.rs`) plus 5 new findings **F36**–**F40** (cross-modal `stats_modals.numeric_field_errors` leak + Print/PowerStudio/GraphModal resets, `PairwiseComparisons` unavailable CLD source + mixed brackets + out-of-range bounds, `BubblePlot` `multivariate: None` no-op + mode toggle-back, global `scrub_unit_invalid_err` leak via `sync_scrub_owner_scope`, and graph-modal no-op undo spam + `FormatImage.display_unit` leak + `InsertModelEquation` clamp + `FormCtx::f64_input_validated` guard). Verification: `untouched_dialogs_layout` **21 passed, 0 failed** (`8.73s`), `graph_and_app_modals` 86/86, `dialogs_canvas` 14/14, `dialog_hygiene` 23/23 (1 ignored), `curvebook-ui-state` 92/92, `curvebook-ui-egui --lib` 637/637, `curvebook-engine --lib` 161/161, clippy 0 warnings. Dispatched `prover` for full combined verification before Round 2 review & blind search.
- 12:59 `prover` completed Round-2 combined full-suite verification on `55cf61a00`: `untouched_dialogs_` **81/81** (`36.34s`), full `ui_shell_suite` **886/886** (6 ignored, `53.76s`), `human_wf_suite` **118/118** (`20.08s`), `curvebook-ui-state` **93/93**, `curvebook-ui-egui --lib` **638/638**, `curvebook-engine --lib` **161/161**, full `core_suite` **643/643** (`27.74s`) -> **2,539 passed, 0 failed**; `cargo clippy --all-targets -- -D warnings`: **0 warnings**; all 18 local `xtask` policy/layers/fmt checks passed.
- 13:02 Round-2 `reviewer-2` (#50) and `blind-searcher-3` (#51) completed:
  - `reviewer-2` verified `AGENTS.md` & LOC caps clean and caught 7 cross-lane/polish defects (`Print` `print_saved_bleed_pt`/`unit` leak, `transform_modals` mid-session locale switch overwriting unsaved edits, `sync_scrub_owner_scope` missing `Power`/`Print`/`ExportFigure`/`Preferences`, `ImportReshape` zero-idle reopen leak, `DecimalFormat` DataTable already-selected radio undo, `EqualizeScaling` `open_session_seq`, mid-session toggle-back memory updates, plus 2 test-hardening notes).
  - `blind-searcher-3` independently confirmed F9 (`ChangeDataAnalyzed`) and uncovered new untouched-dialog gaps: saved KM (`compute_rmst: true, rmst_horizon: None`) failing untouched OK (`BadInput`), `InfoView`/`RelinkExternalSource` unconditional no-op commits, `ChangeGraphType` `PartsOfWholeLayout::StackedFractionBar` mis-hydration as Donut, `ConvertArchetype` rendering unsupported `Survival`/`PartsOfWhole`/`Nested` enabled and silently falling back to `Column`, 5 ignored auto-graph checkboxes on existing analyses, `PairwiseComparisons` `BracketsOnly` `cld_enabled` sync, `mv.constant_radius` clamping, and toggle-off/back value drops.
  - Synced all 4 lane worktrees to `55cf61a00` and dispatched the Round-2 polish wave across 4 disjoint lanes.
- 13:19 `fit-transform-guard` completed Round-2 polish (`5698c4b25`, cherry-picked as `46e46f54a`): fixed `#50 #2` (in-place relocalization of transform numeric drafts & `SyncedTransformEditBaseline` on mid-session locale switch preserving unsaved edits), hardened `adversarial.rs` probe assertions, and fixed **F41** (`FitModal` toggle-off/back memory for comparison, contrasts, X range, ROUT Q, and fit flags) and **F42** (`FitModal` & `Simulate` ignored controls disabled with clear reasons). Verification: `untouched_dialogs_fit_transform` **27 passed, 0 failed** (`17.75s`), `ui-egui --lib` 638/638, `stats_and_fit_modals` 59/59, `fit_constraints_and_layout` 3/3, `dialog_hygiene` 23/23 (1 ignored), `simulate` 4/4, clippy `--all-targets` 0 warnings.
- 13:23 `studio-fixer` completed Round-2 polish (`4ae77aacc`, cherry-picked as `dfeaf2553`): 19/19 red-first sub-checks fixed — `#50 #5` (`DecimalFormat` DataTable already-selected radio / toggle-back zero undo), hardened `app_and_workspace.rs` widget assertions, **F43** (`InfoView` Save/Enter, `MetadataHooks` Save Constant, and `RelinkExternalSource` untouched no-op commits), **F44** (`ConvertArchetype` disabled unsupported `Survival`/`PartsOfWhole`/`Nested` radios instead of silently converting to `Column`), and **F45** (Graph Inspector `mv.constant_radius` clamping, `oor_omit -> oor_clamp`, `bar_width_auto`, `hide_fitted_curve`, and disabled ignored controls for `PartsOfWhole` Axes, non-applicable Error Bars, and `CategoricalSummary` hulls/ellipses; kept `size_uniform`/`size_variable` enabled per existing test `studio_and_footer.rs:3469-3495`). Verification: `untouched_dialogs_layout` **34/34**, `graph_and_app_modals` 86/86, `studio_and_footer` 60/60, `makie_inspector_wiring` 10/10, `dialog_hygiene` 23/23 (1 ignored), `ui-egui --lib` 638/638, clippy 0 warnings.
- 13:26 `stats-guard` completed Round-2 polish (`783fb0eaa`, cherry-picked as `33021ea92`): 23/23 red-first sub-checks fixed — `#50 #7` (mid-session toggle-back saves in `descriptive_outlier.rs` and `edit_params/mutations.rs`), **F46** (disabled ignored auto-graph checkboxes `edit.pca.biplot`, `edit.cluster.dendrogram`, `edit.curve_calc.create_graph` on existing analyses; kept `edit.corr.all_pairs`/`heatmap` enabled per existing tests `stats_and_fit_modals.rs:3415-3428` & `human_wf_13_18.rs:635-645`), **F47** (exposed `MultiplicityMethod::{DunnettT3, TamhaneT2, NewmanKeuls, LinearTrend}` in `stat_anova_modal` and disabled `edit.fac.order.3` on 2-way Grouped; kept `edit.rm.df_kenward_roger`/`satterthwaite` enabled per `form_ctx_parity.rs:284`), and **F48** (`StatsToggleMemory` across all 15 toggle-off/back transitions in `stats_modals`). Verification: `untouched_dialogs_stats` **28/28** (`29.85s`), `stats_and_fit_modals` 59/59, `form_ctx_parity` 8/8, `human_wf_13_18` 10/10, `human_wf_32_37` 6/6, `ui-state` 93/93, `ui-egui --lib` 638/638, clippy 0 warnings.
- 13:30 `layout-guard` completed Round-2 polish (`4c6462c0c`, cherry-picked as `e77d9fd4d`): 8/8 red-first items fixed — `#50 #1` (`pub(crate) reset_print_spinners()` clearing `print_saved_bleed_pt` & `unit` across all close/cancel/reopen paths), `#50 #3` (`sync_scrub_owner_scope` wired for `PowerAndSampleSize`, `Print`, `ExportFigure`, `Preferences`, `EqualizeScaling`), `#50 #4` (`ImportReshape` programmatic cancel & zero-idle reopen reset via `reshape_session_seq`), `#50 #6` (`EqualizeScaling` `open_session_seq` + `push_id`), `#50 #7` (`BubblePlot` mid-session toggle memory, non-sticky `edited`, widened constant radius), **F49** (saved KM `compute_rmst: true, rmst_horizon: None` untouched OK succeeds as no-op in `commit_edit_params_action`), **F50** (`ChangeGraphType` `PartsOfWholeLayout::StackedFractionBar` mapped to new `presets::PARTS_STACKED_BAR` + `graph_type.style.parts.stacked_bar`), and **F51** (`PairwiseComparisons` `BracketsOnly` `cld_enabled` sync & disabling bracket controls under `CompactLetterDisplayOnly` + `ChangeGraphType` Survival/ErrorBar/Summary gating, preserving `col.before_after` summary per `graph_and_app_modals.rs:134`). Verification: `untouched_dialogs_layout` **39/39** (`13.67s`), `human_wf_suite` **118/118** (`21.65s`), `ui-state` 93/93, `ui-egui --lib` 638/638, `engine --lib` 161/161, clippy 0 warnings. Dispatched final full-suite verification (`prover`) and fresh `reviewer-3`.
- 13:39 `prover` ran combined verification on `6ea3e8b63`: **97/97** `untouched_dialogs_` (`36.69s`), `human_wf_suite` **118/118**, `ui-state` **93/93**, `ui-egui --lib` **638/638**, `engine --lib` **161/161**, full `core_suite` **643/643**, clippy `--all-targets` **0 warnings**, all 18 local `xtask` checks green; full `ui_shell_suite` (**901/902**) caught one untranslated German `disabled_reason` in `series_controls.rs:665`.
- 13:42 `reviewer-3` (#65) completed final adversarial review (`AGENTS.md` & LOC caps clean across whole PR) and flagged 5 surgical defects: `#65 #1` (P1 F46 regression: auto-graph checkboxes on existing PCA/Clustering/CurveCalculus should disable only when a linked graph already exists), `#65 #2` (P2 stale `MultipleRowTTests` toggle memory on explicit edits), `#65 #3` (P2 `mv.constant_radius`/`min_radius` normalize still clamping `1..=24`), `#65 #4` (P2 cross-project leak of `GraphInspectorEguiState::saved_*`), `#65 #5` (P3 `EXPORT_FIGURE_SEED_SEQ` thread-local shared across windows).
- 13:51 All 3 surgical Round-3 fixes landed cleanly:
  - `stats-guard` (`bf5780a78` -> `d114c3a43`): fixed `#65 #1` (`linked_graph_create_enablement` matching `commit_intents.rs:326-352`) and `#65 #2` (clear stale `row_t_*` toggle memory on explicit user edits) -> `untouched_dialogs_stats` **28/28**, `stats_and_fit_modals` 59/59, clippy 0 warnings.
  - `layout-guard` (`6f6133559` -> `008b4489d`): fixed `#65 #5` (per-`CanvasDialogState` `export_figure_open_seq` isolating multi-window desktop sessions) -> `untouched_dialogs_layout` **43/43**, `ui-state` 93/93, clippy 0 warnings.
  - `studio-fixer` (`e3b5c8209` -> `4d6740732`): fixed `#64` (added 3 localized studio gating keys across all 17 locales in `crates/i18n/locales/catalog.tsv`, `i18n_theme` **10/10**, `curvebook-i18n` **12/12**), `#65 #3` (widened `mv.{constant,min,max}_radius` & `overlay_pending_multivariate` to `0.5..=144.0`), and `#65 #4` (`clear_saved_toggle_memory()` called in `reset_ephemeral_project_state()` and `project.instantiateTemplate`) -> `untouched_dialogs_layout` **43/43**, clippy 0 warnings.
- 13:52 Updated `docs/audit/classes.md` (`untouched-dialogs` -> `guarded`) and dispatched `prover` for final green full-suite & `xtask` verification before Step 6 handover.
- 13:58 `prover` confirmed FINAL GREEN VERIFICATION on `29fac1ba8`: `untouched_dialogs_` **99/99** (`36.14s`), full `ui_shell_suite` **904/904** (6 ignored, `52.95s`), full `human_wf_suite` **118/118** (`20.03s`), `curvebook-i18n` **12/12** (`0.03s`), `curvebook-ui-state` **93/93** (`11.36s`), `curvebook-ui-egui --lib` **638/638** (`1.88s`), `curvebook-engine --lib` **161/161** (`0.69s`), full `core_suite` **643/643** (`26.67s`) -> **2,569 passed, 0 failed**; `cargo clippy --all-targets -- -D warnings` **0 warnings**; all 18 local `xtask` policy/layers/fmt/i18n/schemas/citations checks passed.
- 13:59 Removed all 3 proof worktrees, all 4 lane worktrees, and all `/tmp/cb-run-2026-12-29*` build folders. Completing draft PR #738 and writing final report.

## Findings

### F1: Visiting the Standard Functions tab in Transform Values destroys saved pharmacology presets
- **Severity:** `P1` · **State:** fixed (`ee68a02ef`: `transform_values.rs` now drives mode tab purely from `state.values.pharmacology_mode` instead of clearing `pharmacology_preset` on tab switch)
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs:224-240`
- **What the user sees:** Opening an existing Pharmacology transform (`LineweaverBurk`, `EadieHofstee`, `HanesWoolf`, `Scatchard`, or `Hill`), inspecting the `Standard Functions` tab, switching back to `Pharmacology`, and clicking OK silently clears `pharmacology_preset` to `None` and reverts `auto_title` (e.g., `"Lineweaver-Burk transform"` -> `"Transform"`).
- **Smallest case:** Save `TransformAnalysisSpec::Math { pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk), .. }` -> open `ui.editParams.open` -> click `edit.transform.mode.standard` -> click `edit.transform.mode.pharmacology` -> click `modal.ok`.

### F2: Confirming Remove Baseline without edits drops explicit `baseline_kind` and mutates `baseline_columns`
- **Severity:** `P2` · **State:** fixed (`ee68a02ef`: `SyncedTransformEditBaseline` in `transform_modals/{state,mod}.rs` skips untouched rebuild/overwrite across all transform branches)
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mod.rs:582-591`, `remove_baseline.rs:82-151`
- **What the user sees:** Opening a saved Remove Baseline transform with explicit `baseline_kind: Some(ColumnsRowWise(..))` or `ColumnsMean` / `Constant` + legacy `baseline_columns` and clicking OK without editing unconditionally rebuilds `spec.kind`, dropping `baseline_kind` or mutating `baseline_columns` (`[]` -> `[0,1]` or `[0]` -> `[]`).
- **Smallest case:** Save `TransformAnalysisSpec::RemoveBaseline { baseline_columns: vec![0, 1], operation: BaselineOperation::Ratio, baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0, 1])), retain_unselected_columns: false }` -> open `ui.editParams.open` -> click `modal.ok`.

### F3: Confirming Extract and Rearrange without edits mutates `selected_data_sets`
- **Severity:** `P1` · **State:** fixed (`ee68a02ef`: `SyncedTransformEditBaseline` short-circuits untouched `ExtractAndRearrange` commits so `selected_data_sets` is never overwritten)
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mod.rs:614-649`, `extract.rs:861-889`
- **What the user sees:** Opening a saved Extract & Rearrange transform (`SelectAndTransform` with `roles: Some(..)`) and clicking OK without editing unconditionally overwrites `spec.selected_data_sets`, rewriting `[]` to `[2, 3, 0, 1]` when no derived columns exist or wiping `[0, 2, 3]` to `[]` when derived columns exist.
- **Smallest case:** Save `TransformAnalysisSpec::SelectAndTransform { target_archetype: TableKind::Xy, roles: Some(ExtractRoleBindings { x: Some(Name("Dose")), response: Some(Name("Response")), .. }), .. }` with `selected_data_sets: []` -> open `ui.editParams.open` -> visit both tabs -> click `modal.ok`.

### F4: Confirming Change Graph Type without edits overwrites 5 `DiagnosticPlotKind` variants and mutates Histogram title/style
- **Severity:** `P1` · **State:** fixed (`bc149da14`: mapped all 5 `DiagnosticPlotKind`s in `graph_type.rs`, preserved `initial_graph_kind` [also preventing `Contingency` Interleaved/Separated -> `Grouped` downgrade] and `initial_histogram_display_style`, and gated Histogram title/output rewrite in `graph_presets.rs`)
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_type.rs`, `crates/engine/src/cmd/graph_presets.rs`
- **What the user sees:** Opening Change Graph Type on a `ParameterCorrelationHeatmap`, `HomoscedasticityPlot`, `ActualVsPredictedPlot`, `ResidualVsRowPlot`, or `GapStatisticPlot` and clicking Apply or OK silently converts the graph into `Heatmap`, `ResidualPlot`, or `Dendrogram`; on a Histogram it changes `y_axis.title` (`"Y"` -> `"Number of values"`) and turns cumulative `Bars` into `XyCurve`.
- **Smallest case:** Open `ui.changeGraphType.open` on a graph with `DiagnosticPlotKind::HomoscedasticityPlot` (or a cumulative Histogram with `display_style: Bars`) and click `modal.apply` or `modal.ok`.

### F5: Confirming Pairwise Comparisons without edits adds `compact_letter_display.offset_pt = 6.0`
- **Severity:** `P2` · **State:** fixed (`bc149da14`: added `cld_offset_explicit` / `synced_cld` / `synced_display_mode` in `graph_overlays.rs` & `pairwise.rs`, preserving `offset_pt: None` on untouched confirm and partial edits)
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs` (`sync_from_graph`, `cld_commit_intent`)
- **What the user sees:** Opening Pairwise Comparisons on a graph with `CompactLetterDisplaySpec { offset_pt: None, .. }` and clicking Apply or OK without editing silently pins `offset_pt` to `Some(6.0)`.
- **Smallest case:** Save a Column graph with `CompactLetterDisplaySpec { offset_pt: None, .. }` -> open `ui.graph.pairwise.open` -> click `modal.apply` or `modal.ok`.

### F6: Format Selected Points does not load existing `PointStyleOverride`s and disables OK
- **Severity:** `P2` · **State:** fixed (`bc149da14`: added `seed_from_graph` and `initial_*` diff commit in `format_points.rs` and enabled OK when `had_existing_overrides` is true in `modal_predicates/buttons.rs`)
- **Location:** `crates/ui-state/src/dialogs_canvas/workspace_dialogs/format_points.rs`, `crates/ui-state/src/modal_predicates/buttons.rs`
- **What the user sees:** Selecting a point that already has saved `PointStyleOverride`s and opening Format Selected Points shows all override fields cleared and disables `modal.ok` (`"Specify at least one visual override ... or Clear"`), blocking untouched confirmation.
- **Smallest case:** Save a `PointStyleOverride` on point `(0, 1)`, select that point, open `FormatSelectedPoints`, and attempt to click `modal.ok`.

### F7: Focusing and blurring `FormatImage` width without typing rounds `>2`-decimal saved widths
- **Severity:** `P2` · **State:** fixed (`bc149da14`: tracked `opened_text`/`edited`/`val_bits` in `LocalizedNumericStepper::show` and synced `opened_draft_text` in `render_scrub_unit_badge` so unedited blur/unit-switches never overwrite `*val` with rounded display text)
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/canvas_modals.rs` (`format_drag_value_localized`, `LocalizedNumericStepper`)
- **What the user sees:** Opening Format Image on an embedded image with fractional width (e.g. `137.125 pt`), focusing and blurring the width input without typing, and clicking Apply or OK rounds `bounds_pt.width` to `137.13` in both `en` and `de` locales.
- **Smallest case:** Save an `EmbeddedImage` with `bounds_pt.width = 137.125`, open `FormatImage`, focus `format_image.width_pt` without typing, and click `modal.apply` or `modal.ok`.

### F8: Confirming Decimal Format without edits wipes mixed per-column `display_decimals`
- **Severity:** `P1` · **State:** fixed (`bc149da14`: added `all_cols_mixed` and `dirty` in `app_modals/shell_actions.rs` so untouched mixed-column tables show neither Automatic nor Fixed selected and skip emitting `TableSetDisplayDecimals`)
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs` (`build_decimal_format_modal`, `emit_shell_action_commit`)
- **What the user sees:** Opening Decimal Format on an XY, Column, or Multiple Variables table whose columns have different `display_decimals` (e.g. `Some(3)` and `Some(6)`) defaults to `"All Columns"` + `automatic: true` and clicking OK wipes every column's saved decimal places to `None`.
- **Smallest case:** Set `data_sets[0].display_decimals = Some(3)` and `data_sets[1].display_decimals = Some(6)` on a table -> open `ui.table.decimalFormat.open` -> click `modal.ok`.

### F9: Confirming Change Data Analyzed without edits silently retargets the analysis to another table
- **Severity:** `P2` · **State:** left (strict expected failure `change_data_analyzed_two_tables_f9_expected_failure` with `#[should_panic(expected = "F9")]`, pending **Decision #1** because existing test `aud09_49` in `crates/ui-egui/src/dialogs_canvas/tests.rs:514-518` explicitly asserts pre-selecting `!= current_source_id`)
- **Location:** `crates/ui-state/src/dialogs_canvas/results_hooks.rs:46-50` (`open_for_result`)
- **What the user sees:** When a project has two compatible data tables (`ds-1`, `ds-2`) and an analysis on `ds-1`, opening Change Data Analyzed pre-selects `ds-2` instead of `ds-1`, so clicking OK without editing silently switches `source_sheet_id` from `ds-1` to `ds-2`. (Verify in Step 4 whether pre-selecting another table is intentional or should preserve current/require explicit choice.)
- **Smallest case:** Project with compatible Column tables `ds-1` and `ds-2` and an analysis on `ds-1` -> open `ChangeDataAnalyzed` -> click `modal.ok`.

### F10: Saved PCA with cumulative variance target in `(0, 1)%` cannot be confirmed
- **Severity:** `P2` · **State:** fixed (`34c1c4a27`: aligned `mv_design.rs:309` bounds to `LeftOpenRange(0.0, 100.0)` matching engine `(0.0, 100.0]`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/mv_design.rs:309`
- **What the user sees:** Opening Edit Parameters on a valid saved PCA with `ComponentRetentionRule::CumulativeVariancePercent(0.5)` immediately disables `modal.ok` / `modal.apply` (`"Target variance (%): value must be between 1 and 100."`).
- **Smallest case:** Save `MultivariateSpec { method: Pca, retention: CumulativeVariancePercent(0.5) }` -> open Edit Parameters -> attempt `modal.ok`.

### F11: Saved LOWESS curve smoothing with span in `(0, 0.05)` cannot be confirmed
- **Severity:** `P2` · **State:** fixed (`34c1c4a27`: aligned `curve_ops.rs:141` bounds to `LeftOpenRange(0.0, 1.0)` matching engine `(0.0, 1.0]`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/curve_ops.rs:141`
- **What the user sees:** Opening Edit Parameters on a valid saved `CurveCalculus::SmoothLowess` analysis with `span = 0.025` immediately disables `modal.ok` / `modal.apply` (`"LOWESS span fraction (0–1): value must be between 0.05 and 1."`).
- **Smallest case:** Save `CurveCalculusSpec { operation: SmoothLowess { span: 0.025, .. } }` -> open Edit Parameters -> attempt `modal.ok`.

### F12: Saved Linear Regression with `extend_line_to_x_intercept`, `x_range_filter`, and one-sided `plot_x_max` cannot be confirmed
- **Severity:** `P2` · **State:** fixed (`34c1c4a27`: stopped substituting `x_range_filter` for omitted plot bounds when `extend_line_to_x_intercept` is true in `linear_regression.rs`, `stat_params.rs`, and `edit_params/fit_inputs.rs`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{linear_regression.rs:162,stat_params.rs:988}`, `crates/ui-egui/src/dialogs_canvas/edit_params/fit_inputs.rs:42`
- **What the user sees:** Opening Edit Parameters on a valid saved Linear Regression with `extend_line_to_x_intercept: true`, `x_range_filter: Some((Some(5.0), Some(20.0)))`, `plot_x_min: None`, `plot_x_max: Some(4.0)` displays `"The curve start X must be strictly less than the curve end X."`, disabling `modal.ok` and failing commit.
- **Smallest case:** Save that valid `LinearRegressionSpec` -> open Edit Parameters -> visit Range tab -> attempt `modal.ok`.

### F13: Cancelling an invalid draft and reopening the same analysis permanently disables OK (state leak across `stat_anova_modal`, `stats_modals`, `power_studio`)
- **Severity:** `P1` · **State:** fixed (`34c1c4a27`: added monotonic `open_session_seq` on `EditAnalysisParametersState` and reset all transient drafts/errors/disclosures/spinners on `sheet_id` or `open_session_seq` change)
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/{mod.rs,state_sync.rs}`, `crates/ui-egui/src/egui_shell/{stat_anova_modal/mod.rs,stats_modals/{mod.rs,stat_params.rs},power_studio/mod.rs}`
- **What the user sees:** Typing an invalid value (e.g. `999` in One-Way ANOVA Trimmed Means `%`), clicking Cancel, and reopening the same result sheet leaves `numeric_field_errors` populated because closed frames do not run modal renderers, permanently disabling `modal.ok` on subsequent untouched opens; direct sheet switches in Power Studio also leave spinner edit state live.
- **Smallest case:** Open TrimmedMeans One-Way ANOVA -> type `"999"` in `edit.anova.trim_percent` -> click `modal.cancel` -> reopen the same sheet -> `modal.ok` is disabled.

### F14: Escape-dismiss or direct same-sheet reopen leaks invalid drafts/toggles across `fit_modal` and all 8 `transform_modals`
- **Severity:** `P1` · **State:** fixed (`55288722f`: keyed `fit_modal` and `transform_modals` session resets on `EditAnalysisParametersState::open_session_seq` and called `reset_session_drafts` in `sync_fit_modal_state`)
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/{mod.rs,helpers.rs}`, `crates/ui-egui/src/egui_shell/transform_modals/{state.rs,mod.rs}`
- **What the user sees:** Dismissing `fit_modal` or any `transform_modal` with Escape (`close_active_modal`) or reopening the same sheet via `ui.editParams.open` leaks stale validation errors and draft edits: 7 of 8 transform modals keep `modal.ok` permanently disabled on reopen, `fit_modal` leaks `inline_hook_param`/invalid draft strings, and `ExtractAndRearrange` silently commits a cancelled `include_variable_name_prefixes` toggle on untouched reopen + OK (19/30 red-first probes failed).
- **Smallest case:** Open `ExtractAndRearrange` -> toggle `include_variable_name_prefixes` -> press Escape (`close_active_modal`) -> reopen same result sheet -> click `modal.ok` without editing -> cancelled toggle is committed.

### F15: Nonlinear Fit Compare tab Parameter Contrasts ignores `MultipleVariables` curve datasets
- **Severity:** `P2` · **State:** fixed (`0996604aa`: `fit_dataset_entries_for_contrasts` now resolves MV curves via `extract_datasets_from_sheet_multi`)
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/compare.rs:55-74, 265-285`
- **What the user sees:** Opening a saved `MultipleVariables` nonlinear regression with `parameter_contrasts: Some(..)` disables `fit.cmp.contrast.enable` (`"Curve parameter contrasts require at least two fitted datasets."`) and shows it unchecked, hiding active contrast settings.
- **Smallest case:** Save grouped MV `NonlinearRegression` with `parameter_contrasts: Some(VsControl { control_dataset_index: 1 })` -> open Edit Parameters -> visit Compare tab.

### F16: Mid-session locale decimal-separator switch breaks untouched Transform dialogs
- **Severity:** `P2` · **State:** fixed (`0996604aa`: tracked `synced_edit_decimal_sep` in `transform_modals/{state.rs,mod.rs}` and reformatted localized numeric drafts without marking dirty)
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mod.rs:306-425`
- **What the user sees:** Opening a saved Transform (`Math`, `Normalize`, `RemoveBaseline`, or `Simulate`) with a fractional number in German (`"1,5"`) and switching locale to English while open causes untouched parsing to fail and disables `modal.ok`.
- **Smallest case:** Open saved `Math` transform with `1.5` in `de` locale -> switch locale to `en` while modal is open -> `modal.ok` is disabled.

### F17: Non-MV `SelectAndTransform` saved with extract flags reopens in `MvFilterAndTransform`
- **Severity:** `P2` · **State:** fixed (`0996604aa`: added `is_extract_rearrange_spec` in `transform_modals/mod.rs` with sticky edit flag)
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mod.rs:223-241`
- **What the user sees:** Reopening a non-MV `SelectAndTransform` with `roles: None`, empty filter/derived columns, and `complete_rows_only: true` or `include_variable_name_prefixes: true` opens `MvFilterAndTransform` instead of `ExtractAndRearrange`, hiding those saved extract options.
- **Smallest case:** Save non-MV `SelectAndTransform { roles: None, complete_rows_only: true, include_variable_name_prefixes: true, .. }` -> open `ui.editParams.open`.

### F18: Toggling a Nonlinear Fit `Constant` parameter constraint away and back resets its value to `1.0`
- **Severity:** `P3` · **State:** fixed (`0996604aa`: added session-scoped `remembered_constants` in `fit_modal/{mod.rs,helpers.rs,constrain_initial.rs}`)
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/constrain_initial.rs:106-114`
- **What the user sees:** Switching a constrained parameter from `Constant(1.23456789e-9)` to `Free`/`Shared`/`ColTitle` and back to `Constant` loses the earlier value and resets it to `1.0`.
- **Smallest case:** Open Nonlinear Fit with `Bottom = Constant(1.23456789e-9)` -> change to `Free` -> change back to `Constant`.

### F19: Confirming Two-Group Comparison without edits trims or drops `equivalence.reason`
- **Severity:** `P1` · **State:** fixed (`e8f8bb85b`: captured `synced_equivalence_reason` in `edit_params/{mod,state_sync,commit_intents}.rs` and skipped trimming untouched reasons)
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/commit_intents.rs:245-249`
- **What the user sees:** Opening a saved Two-Group Comparison with `equivalence.reason = Some("  pre-registered margin  ")` or `Some("   ")` and clicking OK/Apply silently trims or removes `reason`.
- **Smallest case:** Save `TwoGroupComparison` with padded or whitespace-only `equivalence.reason` -> open Edit Parameters -> click `modal.ok`.

### F20: Focusing and blurring `SimpleLogisticRegression` `plot_x_min`/`plot_x_max` without typing rounds saved floats
- **Severity:** `P1` · **State:** fixed (`e8f8bb85b`: gated `render_checkbox_paired_numeric_input` writes strictly on `resp.changed()`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/linear_regression.rs:58-105`
- **What the user sees:** Focusing and blurring `edit.sl.plot_x_min` or `plot_x_max` without typing overwrites `100000000.00001` with `100000000.0`.
- **Smallest case:** Save `SimpleLogisticRegression` with `plot_x_min: Some(1e8 + 1e-5)` -> open Edit Parameters -> focus and blur `edit.sl.plot_x_min` -> click `modal.ok`.

### F21: `RandomizeGroups`, `RandomSampleRows`, and standalone `PowerStudio` leak invalid drafts/errors on immediate reopen
- **Severity:** `P1` · **State:** fixed (`e8f8bb85b`: tracked R9 session tags & bumped `open_generation` / cleared seed errors in `data_generation.rs`/`stats_modals/mod.rs`; added `WizardUiMemory::standalone_open_seq` synced in `power_studio/mod.rs`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{data_generation.rs,mod.rs}`, `crates/ui-state/src/power_wizard*.rs`, `crates/ui-egui/src/egui_shell/power_studio/mod.rs`
- **What the user sees:** Typing an invalid seed (`"1abc"`) in `RandomizeGroups`/`RandomSampleRows` or an invalid effect in standalone `PowerAndSampleSize`, dismissing, and immediately reopening leaves the stale invalid buffer and error active, disabling `modal.ok`.
- **Smallest case:** Open `RandomizeGroups` -> type `"1abc"` in `rand_groups.seed` -> Cancel/Escape -> reopen -> `modal.ok` is disabled.

### F22: Confirming Linear Regression without edits normalizes `x_range_filter: Some((None, None))` to `None`
- **Severity:** `P2` · **State:** fixed (`e8f8bb85b`: `sync_fit_parameter_inputs` now skips rewriting `x_range_filter` when neither bound text buffer is present)
- **Location:** `crates/ui-egui/src/dialogs_canvas/edit_params/fit_inputs.rs:21-36, 78-94`
- **What the user sees:** Opening a saved Linear Regression with `x_range_filter: Some((None, None))` and clicking OK/Apply mutates it to `None`.
- **Smallest case:** Save `LinearRegressionSpec { x_range_filter: Some((None, None)), .. }` -> open Edit Parameters -> click `modal.ok`.

### F23: Clicking the already-selected family radio or toggling Pilot/Direct mode in Power Studio destroys saved effects
- **Severity:** `P1` · **State:** fixed (`e8f8bb85b`: `PowerWizardState::set_family` early-returns on same family; `power_studio/stages.rs` guards already-active clicks and restores `last_pilot_mode` per family)
- **Location:** `crates/ui-egui/src/egui_shell/power_studio/stages.rs:42-59, 155-182`, `crates/ui-state/src/power_wizard.rs:490-544`
- **What the user sees:** Clicking the already-selected family radio on `TwoProportions` or `LogRankSurvival` with a `Standardized` effect wipes the effect and disables OK; toggling `Pilot -> Direct -> Pilot` drops `PairedDiffDirect`/`RegressionRSquared`.
- **Smallest case:** Save `PowerAnalysisSpec` (`TwoProportions`, `Standardized(0.5)`) -> open Power Studio -> click `power.family.two_proportions` -> `modal.ok` is disabled.

### F24: Legacy-vs-effective display mismatches in MV Kaplan–Meier, One-Way ANOVA, and Factorial ANOVA
- **Severity:** `P2` · **State:** fixed (`e8f8bb85b`: MV KM Data/Design tabs honor `mv_group_columns` & `km_effective_cohort_count`; One-Way ANOVA banner reads `effective_sphericity_correction()` + RM tab adds `edit.sphericity.huynh_feldt`; Factorial banner checks `has_repeated_measures()`)
- **Location:** `crates/ui-egui/src/egui_shell/{stats_modals/{model_formula.rs,mod.rs,stat_params.rs},stat_anova_modal/{mod.rs,design_tab.rs}}`
- **What the user sees:** Saved MV Kaplan–Meier with `mv_group_columns` shows no cohort selected and disables `edit.km.trend`; One-Way ANOVA banner reads legacy `geisser_greenhouse` and hides `HuynhFeldt`; 3-way RM Factorial ANOVA banner shows `"Between-subjects"`.
- **Smallest case:** Open saved MV KM with `mv_group_columns: vec![2, 3]`, RM One-Way ANOVA with `HuynhFeldt`, or 3-way RM Factorial ANOVA.

### F25: Validation errors stuck on collapsed disclosures, inactive tabs, or OneWayAnova delegation permanently block OK
- **Severity:** `P2` · **State:** fixed (`e8f8bb85b`: cleared `numeric_field_errors` before OneWayAnova delegation, synced Linear range and Factorial comparison errors across all tabs, and blocked collapsing `TwoGroup` Advanced while errors exist)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{stat_params.rs,linear_regression.rs,factorial_mv.rs,two_group.rs}`
- **What the user sees:** Fixing the cause of a `LinearRegression` `plot_order` error on the Parameters tab (or switching methods while `TwoGroup` Advanced is collapsed / switching away from Factorial Comparisons) leaves stale errors disabling OK/Apply.
- **Smallest case:** Trigger `plot_order` on Linear Regression Range tab -> switch to Parameters tab -> check `extend_line_to_x_intercept` -> `modal.ok` stays disabled.

### F26: Mid-session locale decimal-separator switch breaks untouched `LinearRegression` dialogs
- **Severity:** `P2` · **State:** fixed (`e8f8bb85b`: tracked `lin_draft_decimal_sep` and added `relocalize_linear_range_drafts`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{stat_params.rs,linear_regression.rs}`
- **What the user sees:** Opening a saved Linear Regression with fractional range bounds in `de` (`"1,5"`) and switching locale to `en` while open fails untouched parsing and disables OK.
- **Smallest case:** Open saved `LinearRegression` with `x_range_filter` in `de` -> switch locale to `en` -> `modal.ok` fails.

### F27: Toggle-away/toggle-back value loss and Factorial `Data` tab parity gaps across stats dialogs
- **Severity:** `P2` · **State:** fixed (`e8f8bb85b`: restored `saved_outlier_*`, remembered `TrimmedMeansAnova`/`YuenT`/`PairedYuenT` and Factorial RM/`three_way_rm_factors`/`HuynhFeldt`, canonicalized Dunnett `control_column = None`, enforced Factorial `Data` tab lock/sync, mapped KM `Dunnett` slug, localized `hypothetical.step`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{descriptive_outlier.rs,factorial_mv.rs,model_formula.rs,stat_params_tabs.rs,two_group.rs}`, `crates/ui-state/src/dialogs_canvas/edit_params/{mod.rs,state_sync.rs,submethod_memory.rs,mutations.rs}`
- **What the user sees:** Toggling ROUT <-> Grubbs, Gaussian/Paired on Trimmed/Yuen methods, or Paired/Matched on Factorial ANOVA loses saved settings; toggling MV factors on Factorial `Data` tab bypasses reference-factor lock; `hypothetical.step` shows dot decimals in `de`.
- **Smallest case:** Open OutlierDetection with ROUT `Q = 2.5%` -> switch to Grubbs -> switch back to ROUT -> `Q` resets to `1.0%`.

### F28: Focusing and blurring Graph Inspector `Axes -> Advanced -> Minor Ticks` mutates Log10 axes (`0 -> 8`) and clamps `> 10`
- **Severity:** `P1` · **State:** fixed (`f7ee303ef`: stopped clamping to `10` on sync, tracked opened/edited state, and gated commit on actual edit + net change)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/{mod.rs,axes_tab/{mod.rs,advanced.rs}}`
- **What the user sees:** Clicking into `inspector.graph.axes.minor_ticks_per_interval` and blurring without typing mutates a Log10 axis from `0` to `8`, clamps `12` to `10`, and pushes spurious `graph.setAxes` undo entries.
- **Smallest case:** Open Graph Inspector on a Log10 graph (`minor_ticks_per_interval: 0`) -> focus & blur `minor_ticks_per_interval` without typing.

### F29: Focusing and blurring Page Layout Inspector `W`/`H` clamps valid saved panel bounds (`< 24` or `> 2000 pt`)
- **Severity:** `P1` · **State:** fixed (`f7ee303ef`: removed unconditional `[24.0, 2000.0]` clamp on unedited focus/blur in `render_selected_panel_bounds_controls`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs:1059-1139`
- **What the user sees:** Focusing and blurring `inspector.layout.panel.width_pt` or `height_pt` on a valid `18.0 x 16.0 pt` or `2400 x 2100 pt` panel silently overwrites its saved bounds to `24.0 x 24.0` or `2000 x 2000`.
- **Smallest case:** Select an `18.0 x 16.0 pt` layout panel -> focus & blur `width_pt`/`height_pt` without typing.

### F30: ResultSheet `Decimal Format…` emits unconditional `AnalysisUpdateParams` on untouched OK and drops `PValueFormat::Custom` threshold
- **Severity:** `P1` · **State:** fixed (`f7ee303ef`: extracted `app_modals/decimal_format.rs`, added dirty/baseline checks so untouched OK is a no-op, rendered `scientific_below` in preview, and preserved `(decimals, scientific_below)` across `Custom -> APA -> Custom`)
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/{decimal_format.rs,shell_actions.rs,mod.rs}`
- **What the user sees:** Confirming `Decimal Format…` untouched on any ResultSheet creates a spurious undo entry (and clamps out-of-range sig_digits); live preview omits custom scientific threshold; switching `Custom -> APA -> Custom` wipes `(5, Some(0.0005))` to `(4, None)`.
- **Smallest case:** Open `Decimal Format…` on a ResultSheet with `PValueFormat::Custom { decimals: 5, scientific_below: Some(0.0005) }` -> click OK (or toggle `APA` -> `Custom`).

### F31: `GraphInspectorEguiState::clear_all_stepping()` omits 5 spinners
- **Severity:** `P2` · **State:** fixed (`f7ee303ef`: added all 5 missing spinners to `clear_all_stepping()`, covering all 22 spinners)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/mod.rs:285-308`
- **What the user sees:** `axis_symlog_linthresh`, `axis_asinh_scale`, `colormap_linthresh`, `colormap_center`, and `volcano_fc_lower` spinners can stay stuck in stepping state across sheet switches.
- **Smallest case:** Set `axis_symlog_linthresh_spinner.stepping = true` -> call `clear_all_stepping()`.

### F32: `ReorderSheets` and `RenameSheet` emit unconditional no-op undo commits on untouched OK
- **Severity:** `P2` · **State:** fixed (`f7ee303ef`: removed no-op `SheetReorder` fallback and skipped unchanged `SheetRename`)
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs:1044-1065`
- **What the user sees:** Opening `Reorder Sheets` or `Rename Sheet` and clicking OK without editing pushes spurious undo entries.
- **Smallest case:** Open `RenameSheet` or `ReorderSheets` (with >=2 sheets) -> click `modal.ok` without edits -> `undo_depth` grows `0 -> 1`.

### F33: Wrong/clamped effective display values in Table Inspector, Page Layout presets, Export Figure, and Graph Inspector
- **Severity:** `P2` · **State:** fixed (`f7ee303ef`: added 3-state `DisplayDecimalsSelection::Mixed`, checked width+height on journal presets, derived Export Figure physical bounds from `[16, 9600] px` at `dpi`, widened Symlog/Asinh bounds to `1e-12..=1e6`, preserved valid out-of-range MV radii)
- **Location:** `crates/ui-egui/src/egui_shell/{trailing_studio/{table_selection.rs,page_layout.rs,graph_inspector/{axes_tab/advanced.rs,advanced_mv_heatmap.rs}},app_modals/export_figure.rs}`
- **What the user sees:** Mixed per-column decimals show `Auto` selected; `85 x 200 mm` page shows `85 mm` preset instead of `Custom`; Export Figure clamps `200 px @ 300 DPI` / `9600 px @ 72 DPI`; Graph Inspector clamps `Symlog10`/`Asinh` `1e-5` and MV radii `0.5`/`48.0 pt`.
- **Smallest case:** Select a table with mixed column decimals (2 & 4) in Table Inspector -> `Auto` chip renders selected.

### F34: Toggle-away and toggle-back drops saved settings across Export Figure, Print, Page Layout, Graph Inspector, and Import Wizard
- **Severity:** `P2` · **State:** fixed (`f7ee303ef`: retained `transparent_bg`, `bleed_pt`, `shared_legend.{merge,unique}`, axis `Symlog10`/`Asinh`, colormap `Symlog10`/`clip_caps`/`nan_color`/`center`, Volcano `fc_lower`/`fc_upper`, and Import Wizard `origin_kind`/`propagate_headers`/`unstack`/`RowWrapBlock <-> Plate96`)
- **Location:** `crates/ui-egui/src/egui_shell/{app_modals/{export_figure.rs,print.rs,mod.rs},trailing_studio/{page_layout_grid.rs,graph_inspector/{axes_tab/{mod.rs,advanced.rs},colormap_controls.rs,data_tab/specialized.rs}},import_wizard/{mod.rs,wizard_stages/{source.rs,steps.rs}}}`
- **What the user sees:** Toggling an option away and immediately back (e.g. PNG `transparent_bg` -> JPG -> PNG, Print `crop_marks` off -> on, `shared_legend` off -> on) permanently resets saved settings to defaults.
- **Smallest case:** Open Export Figure on PNG with `transparent_bg = true` -> select JPG -> select PNG -> `transparent_bg` is `false`.

### F35: Dismiss-and-reopen draft leaks in `ImportReshape`, `ExportPptx`, and `ExportDocx`
- **Severity:** `P2` · **State:** fixed (`f7ee303ef`: unconditionally reset plate drafts in `sync_reshape_drafts_from_app` with close/frame-gap detection; reset `slide_size`/`include_titles`/`vector_mode` in `ExportPptxState::seed_for_doc` and `vector_mode` in `ExportDocxState::seed_for_doc`)
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/mod.rs:547-569`, `crates/ui-state/src/dialogs_canvas/layout_export.rs:815-893`
- **What the user sees:** Plate reshape drafts leak across Cancel/Escape and reopen; `ExportPptx` and `ExportDocx` retain previous session options across document switches/reopens.
- **Smallest case:** Edit plate drafts in `ImportReshape` -> Cancel -> reopen -> edited drafts remain populated.

### F36: Cross-modal `stats_modals.numeric_field_errors` leak and missing Print/PowerStudio/GraphModal close resets
- **Severity:** `P1` · **State:** fixed (`91db8db92`: split modal cleanup in `reset_inactive_modal_views`, scoped `commit_edit_params_action`'s `stats_modals.numeric_field_errors` check to `EguiStatParams`, and wired close/cancel resets across `Print`, `PowerStudio`, and graph modals)
- **Location:** `crates/ui-egui/src/egui_shell/{dialog_actions.rs,inspect_bridge/shell_frame.rs,graph_modals/mod.rs}`
- **What the user sees:** Typing an invalid number in a stats modal and switching to `OneWayAnova`, `FitModal`, `TransformModals`, or `PowerStudio` left stale `stats_modals.numeric_field_errors` blocking untouched OK; cancelling `Print` leaked dirty `print_scale_spinner`.
- **Smallest case:** Type invalid number in `TwoGroup` modal -> dismiss via `close_active_modal` or switch directly to `OneWayAnova` -> click `modal.ok` -> fails with stale error.

### F37: `PairwiseComparisons` overwrites unavailable CLD `result_sheet_id` (or disables OK), clobbers mixed brackets, and clamps CLD bounds
- **Severity:** `P1` · **State:** fixed (`91db8db92`: preserved saved CLD `result_sheet_id` in `sync_from_graph`, split `effective_brackets` into independent style/label/hide flags with no-op guard, and set `refuse_out_of_range = true` on CLD spinners)
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs`, `crates/ui-egui/src/egui_shell/graph_modals/pairwise.rs`
- **What the user sees:** Opening `PairwiseComparisons` on a graph whose CLD points at a temporarily `Failed` or non-primary result sheet silently overwrote `result_sheet_id` to another result (or disabled OK when none available); toggling `hide_non_significant` overwrote heterogeneous bracket styles/labels; saved `36 pt` font / `80 pt` offset clamped to `24 pt` / `48 pt`.
- **Smallest case:** Save a graph with `compact_letter_display.result_sheet_id` pointing at a `Failed` result sheet -> open `PairwiseComparisons` -> click `modal.ok`.

### F38: `BubblePlotInspector` mutates `multivariate: None` on untouched OK and drops settings on mode toggle-back
- **Severity:** `P1` · **State:** fixed (`91db8db92`: added synced baseline `is_unchanged()` to skip no-op `graph.setSpec`, guarded already-selected Plot/Color buttons, and restored loaded Plot/Color/Size variants on toggle-back)
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs`, `crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs`, `crates/ui-egui/src/egui_shell/dialog_actions.rs`
- **What the user sees:** Opening `BubblePlotInspector` on a `MultipleVariables` graph with `multivariate: None` and clicking OK materialized `Some(default)` and pushed an undo entry; toggling Plot/Color/Size mode away and back mutated 10 saved fields.
- **Smallest case:** Open `BubblePlotInspector` on a `MultipleVariables` graph with `multivariate: None` -> click `modal.ok`.

### F39: Global `scrub_unit_invalid_err` alert leaks across cancel/reopen and target switches
- **Severity:** `P1` · **State:** fixed (`91db8db92`: added `open_session_seq` across graph modal states, tracked `(modal_surface, active_dialog)` transition counter in `sync_scrub_owner_scope`, and reset graph modal spinners on session change)
- **Location:** `crates/ui-egui/src/egui_shell/{unit_spinners/mod.rs,inspect_bridge/shell_frame.rs,graph_modals/{mod.rs,state.rs}}`, `crates/ui-state/src/dialogs_canvas/{graph_overlays.rs,graph_layout_dialogs.rs,workspace_dialogs/format_points.rs}`
- **What the user sees:** Typing `"abc"` into a scrub spinner (e.g. `pairwise.cld_font_size`), cancelling, and reopening the same or another target with the same saved value leaked the stale red error alert onto the untouched dialog because `set_scrub_owner_scope` had zero production callers.
- **Smallest case:** Open `PairwiseComparisons` -> type `"abc"` in `pairwise.cld_font_size` -> Cancel -> reopen same graph -> `pairwise.cld_font_size.error` still displays.

### F40: Graph modals emit no-op undo entries on untouched OK, leak `FormatImage.display_unit`, clamp `InsertModelEquation` font, and omit `f64_input_validated` unchanged guard
- **Severity:** `P2` · **State:** fixed (`91db8db92`: added `is_unchanged()`/`is_unchanged_existing()` fast paths across graph modals, reset `FormatImage.display_unit = Points` on open, set `eq_font_spinner.refuse_out_of_range = true`, and added `draft != canonical` guard in `FormCtx::f64_input_validated`)
- **Location:** `crates/ui-state/src/dialogs_canvas/{graph_layout_dialogs.rs,graph_overlays.rs}`, `crates/ui-egui/src/egui_shell/{graph_modals/insert_equation.rs,dialog_actions.rs,form_ctx/mod.rs}`
- **What the user sees:** Confirming `FormatImage`, `FormatEmbeddedTable`, `InsertModelEquation`, or `ChangeGraphType` untouched pushed spurious undo entries; `FormatImage` leaked `Millimeters` across reopens; `InsertModelEquation` clamped `48 pt` to `36 pt`; `FormCtx::f64_input_validated` lacked an unchanged guard on focus/blur.
- **Smallest case:** Open `FormatImage` -> switch unit to `mm` -> Cancel -> reopen -> unit is still `mm`, and untouched OK grows `undo_depth` `0 -> 1`.

### F41: `FitModal` toggle-off-and-back drops comparison, contrast, X-range, ROUT Q, and flag rules
- **Severity:** `P2` · **State:** fixed (`46e46f54a`: added session-scoped `RememberedFitComparison` / contrast / X-range / ROUT Q / flag-rule memory on `FitModalEguiState`, cleared on session reset)
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/{mod.rs,helpers.rs,compare.rs,range_weight.rs,output.rs}`
- **What the user sees:** Toggling `fit.cmp.none`, `fit.cmp.contrast.enable`, `fit.wr.x_range_enable`, `RoutOutlierElimination { fdr_q_percent }`, or `fit.flags.enable` off/away and back resets saved settings to defaults.
- **Smallest case:** Open Nonlinear Fit with `ParameterEqualsTheoretical { HillSlope, 2.75 }` -> click `fit.cmp.none` -> click `fit.cmp.aicc` -> `comparison_question` becomes `None`.

### F42: `FitModal` and `Simulate` enable controls silently ignored by the engine
- **Severity:** `P2` · **State:** fixed (`46e46f54a`: disabled `fit.outlier.cleaned_tab` under `OutlierHandling::None`, CI/bands under `FitMethod::RobustCauchy`, and XY fields under `SimulationMode::Column`/`Contingency2x2` with explicit reasons)
- **Location:** `crates/ui-egui/src/egui_shell/{fit_modal/{range_weight.rs,output.rs},transform_modals/{helpers.rs,simulate.rs}}`
- **What the user sees:** `fit.outlier.cleaned_tab` stays enabled with no outlier handling, CI/bands stay enabled under `RobustCauchy`, and XY equation/bounds/noise inputs stay enabled under `Column` or `Contingency2x2` simulation modes.
- **Smallest case:** Open Nonlinear Fit with `OutlierHandling::None` -> `fit.outlier.cleaned_tab` renders enabled despite engine ignoring it.

### F43: `InfoView` Save/Enter, `MetadataHooks` Save Constant, and `RelinkExternalSource` emit unconditional mutations on untouched confirm
- **Severity:** `P2` · **State:** fixed (`dfeaf2553`: added `constant_edit_needs_commit` in `info_view.rs`, `constant_draft_matches_existing` in `metadata_hooks.rs`, and `relink_source_is_unchanged` in `external_links.rs`/`shell_actions.rs`)
- **Location:** `crates/ui-egui/src/egui_shell/{info_view.rs,trailing_studio/metadata_hooks.rs,app_modals/{external_links.rs,shell_actions.rs}}`
- **What the user sees:** Pressing Save or Enter on an opened unedited Info constant pushes a spurious `info.setConstant` undo entry; confirming `RelinkExternalSource` untouched runs `table.relinkSource` (even erroring if the linked path is unavailable).
- **Smallest case:** Open an Info constant -> click Save or press Enter without typing -> `undo_depth` grows `0 -> 1`.

### F44: `ConvertArchetype` enables unsupported target archetypes (`Survival`, `PartsOfWhole`, `Nested`) and silently converts to `Column`
- **Severity:** `P1` · **State:** fixed (`dfeaf2553`: disabled unsupported target radios with clear reason in `import_wizard/convert_modal.rs`)
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/convert_modal.rs:30-42`
- **What the user sees:** Selecting `Survival`, `PartsOfWhole`, or `Nested` in `Convert Table Format` appears enabled but silently falls back to `Column` in the engine.
- **Smallest case:** Open `ConvertArchetype` on an XY table -> `convert.target.survival` renders enabled despite engine fallback to `Column`.

### F45: Graph Inspector clamps `mv.constant_radius`, loses `domain_clamp`/`bar_width`/`regression_overlay` on toggle-back, and enables ignored `PartsOfWhole` axes / error bars / `CategoricalSummary` overlays
- **Severity:** `P2` · **State:** fixed (`dfeaf2553`: widened `mv.constant_radius` spinner bounds, added session caches `saved_mv_domain_clamp`/`saved_bar_width_pt`/`saved_regression_overlay`, returned early on `PartsOfWhole` Axes tab, disabled non-applicable Error Bars and `CategoricalSummary` hulls/ellipses; preserved `size_uniform`/`size_variable` per `studio_and_footer.rs:3469-3495`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/{mod.rs,advanced_mv_heatmap.rs,axes_tab/mod.rs,data_tab/{mod.rs,series_controls.rs}}`
- **What the user sees:** `mv.constant_radius` clamps `0.5`/`32.0 pt` to `1.0`/`24.0 pt`; toggling `oor_omit -> oor_clamp`, `bar_width_auto`, or `hide_fitted_curve` drops saved settings; `PartsOfWhole` Axes, Violin Error Bars, and `CategoricalSummary` convex hulls/confidence ellipses stay enabled despite being ignored by the chart renderer.
- **Smallest case:** Open Graph Inspector on an MV graph with `constant_radius = 0.5 pt` or `CategoricalSummary` -> radius displays clamped `1.0 pt` and `convex_hulls` renders enabled.

### F46: Existing-analysis Edit Parameters enables auto-graph checkboxes that already have a linked graph
- **Severity:** `P2` · **State:** fixed (`33021ea92` + `d114c3a43`: `linked_graph_create_enablement` disables `edit.pca.biplot`, `edit.cluster.dendrogram`, and `edit.curve_calc.create_graph` when a linked graph of that kind already exists on `doc`, matching `commit_intents.rs:326-352`; kept `edit.corr.all_pairs`/`edit.corr.heatmap` enabled per existing tests `stats_and_fit_modals.rs:3415-3428` and `human_wf_13_18.rs:635-645`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{mv_design.rs,curve_ops.rs}`
- **What the user sees:** Reopening an existing PCA, Clustering, or Curve Calculus result whose linked graph already exists shows enabled auto-graph checkboxes that do nothing on OK.
- **Smallest case:** Open Edit Parameters on an existing PCA result that already has a linked `PcaBiplot` graph -> `edit.pca.biplot` renders enabled despite `commit_intents` skipping creation.

### F47: One-Way ANOVA hides 4 saved `MultiplicityMethod` variants and Factorial ANOVA enables 3-way order on 2-way Grouped tables
- **Severity:** `P2` · **State:** fixed (`33021ea92`: exposed `edit.post_hoc.{dunnett_t3,tamhane_t2,newman_keuls,linear_trend}` in `stat_anova_modal/multiple_comparisons.rs` auto-opening `More methods` when saved; disabled `edit.fac.order.3` on 2-way Grouped tables; kept `edit.rm.df_kenward_roger`/`satterthwaite` enabled per `form_ctx_parity.rs:284`)
- **Location:** `crates/ui-egui/src/egui_shell/{stat_anova_modal/multiple_comparisons.rs,stats_modals/factorial_mv.rs}`
- **What the user sees:** Saved One-Way ANOVA specs using `DunnettT3`, `TamhaneT2`, `NewmanKeuls`, or `LinearTrend` show no matching active post-hoc option; 2-way Grouped Factorial ANOVA shows `"Up to 3-way interactions"` enabled though the engine clamps order to 2.
- **Smallest case:** Open Edit Parameters on One-Way ANOVA with `MultiplicityMethod::DunnettT3` -> no matching radio is shown.

### F48: Toggle-off-and-back resets custom parameters across 15 transitions in `stats_modals`
- **Severity:** `P2` · **State:** fixed (`33021ea92`: added session-scoped `StatsToggleMemory` across `TwoGroup`, `DescriptiveStats`, `FrequencyDistribution`, `LinearRegression`, `SimpleLogisticRegression`, `CurveCalculus`, `AreaUnderCurve`, `PCA`, `Contingency`, `MultipleRowTTests`, and `FactorialAnova`)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{mod.rs,stat_params.rs,stat_params_tabs.rs,two_group.rs,descriptive_outlier.rs,linear_regression.rs,curve_ops.rs,mv_design.rs,contingency.rs,nested_row_t.rs,factorial_question.rs}`
- **What the user sees:** Toggling an option off and immediately back (e.g., TOST/BF/Bootstrap, OLS<->Deming, custom percentile, AUC Fixed baseline, PCA parallel seed/retention rule, CohenKappa weighting, Factorial post-hoc `None`->`VsControl`) wipes saved values to hardcoded defaults.
- **Smallest case:** Open `TwoGroupComparison` with custom TOST bounds -> uncheck `edit.tg.tost_enable` -> re-check -> bounds reset to default.

### F49: Saved Kaplan–Meier (`compute_rmst: true, rmst_horizon: None`) fails untouched OK with `BadInput`
- **Severity:** `P1` · **State:** fixed (`e77d9fd4d`: `commit_edit_params_action` now treats unchanged non-dirty non-pending-create `EditAnalysisParameters` OK/Apply as a clean no-op with zero undo and no `analysis.updateParams` round-trip)
- **Location:** `crates/ui-egui/src/egui_shell/dialog_actions.rs:1015-1091`
- **What the user sees:** Opening `EditAnalysisParameters` on a legacy saved Kaplan–Meier result with `compute_rmst: true, rmst_horizon: None` keeps OK enabled, then clicking OK untouched fails with engine `BadInput` (`rmst_horizon is required`).
- **Smallest case:** Save KM analysis with `compute_rmst: true, rmst_horizon: None` -> open `ui.editParams.open` -> click `modal.ok`.

### F50: `ChangeGraphType` mis-hydrates `PartsOfWholeLayout::StackedFractionBar` as `"parts.donut"`
- **Severity:** `P1` · **State:** fixed (`e77d9fd4d`: added `presets::PARTS_STACKED_BAR` in `graph_presets.rs`, mapped `StackedFractionBar => "parts.stacked_bar"` in `graph_type.rs`, and added `graph_type.style.parts.stacked_bar` in `change_graph_type.rs`)
- **Location:** `crates/engine/src/cmd/graph_presets.rs`, `crates/ui-state/src/dialogs_canvas/graph_type.rs:325-328`, `crates/ui-egui/src/egui_shell/graph_modals/change_graph_type.rs`
- **What the user sees:** Opening `ChangeGraphType` on a `StackedFractionBar` graph shows Donut selected and overwrites `StackedFractionBar` with `Donut` when confirming uninitialized or after any other edit.
- **Smallest case:** Open `ui.changeGraphType.open` on a graph with `PartsOfWholeLayout::StackedFractionBar` -> `active_graph_type_option_id` returns `"parts.donut"`.

### F51: `PairwiseComparisons` `BracketsOnly` sets `cld_enabled = true` and `Pairwise`/`ChangeGraphType` enable ignored options
- **Severity:** `P2` · **State:** fixed (`e77d9fd4d`: `PairwiseComparisonsState::sync_from_graph` sets `cld_enabled` false in `BracketsOnly` while preserving stored CLD untouched; disabled bracket controls under `CompactLetterDisplayOnly`; gated `ChangeGraphType` Survival/ErrorBar/Summary controls by preset support, keeping `col.before_after` summary visible per `graph_and_app_modals.rs:134`)
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs:252-270`, `crates/ui-egui/src/egui_shell/graph_modals/{pairwise.rs,change_graph_type.rs}`
- **What the user sees:** Opening `PairwiseComparisons` on a `BracketsOnly` graph with retained `compact_letter_display` set `cld_enabled = true`; `CompactLetterDisplayOnly` left bracket controls enabled; `ChangeGraphType` left Survival/ErrorBar/Summary controls enabled on presets that ignore them.
- **Smallest case:** Open `PairwiseComparisons` on a `BracketsOnly` graph with `compact_letter_display: Some(..)` -> `cld_enabled` becomes `true`.

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class untouched-dialogs
Started / deadline / ended: 2026-12-29 10:42:47 CET / 2026-12-29 17:42:47 CET / 2026-12-29 14:00:33 CET
Result: Built 3 generated untouched-dialogs guard suites (99 tests across stats/ANOVA/power, curve-fit/transform, and graph/layout/app/studio dialogs) proving 5/5 historical bugs on old commits, found 51 violations on today's code (50 fixed, 1 left as strict expected failure pending Decision #1), and verified 2,569 tests green with 0 clippy warnings.
Guard: untouched_dialogs_ across curvebook-ui-egui ui_shell_suite (untouched_dialogs_stats: 28 tests, untouched_dialogs_fit_transform: 27 tests, untouched_dialogs_layout: 44 tests -> 99 tests total, >800 headless egui dialog/inspector round-trips across en/de locales, tab visits, focus/blur, Apply/OK/Cancel, toggle-back, and reopen isolation) · 99 tests per run · 36.14s
Proof on old code: 5 of 5 known bugs caught · missed: none (CB-2064 on 24eb26a5b: 9 passed, 7 failed in 8.97s; CB-2076 & CB-2077 on 8e09269b4: 9 passed, 6 failed in 9.68s; CB-2085 & CB-2086 on 350d33f6c: 8 passed, 6 failed in 34.08s)
Found today: 51 (20 P1, 30 P2, 1 P3) · fixed 50 (20 P1, 29 P2, 1 P3) · left 1 (F9, P2, strict expected failure pending Decision #1)
Blind search: Round 1 (blind-searcher on analysis/fit/transform/power; blind-searcher-2 on graph/layout/inspector/app) found 23 violation groups (F15–F40 + F9 confirmation: equivalence.reason trimming, SimpleLogistic blur rounding, R9/Power/ImportReshape/Export reopen leaks, PowerStudio same-family & pilot toggle wipes, Pairwise unavailable CLD source, BubblePlot multivariate: None mutation, Graph Inspector Minor Ticks & Page Layout W/H blur clamping, ResultSheet DecimalFormat, global scrub_unit_invalid_err leak, no-op undo commits, toggle-back drops — all fixed & guarded); Round 2 (blind-searcher-3 across dark alleys) found 11 more violation groups (F41–F51 + F9 confirmation: saved KM rmst_horizon: None untouched OK BadInput, InfoView/RelinkExternalSource no-op commits, ChangeGraphType StackedFractionBar -> Donut, ConvertArchetype unsupported target fallback to Column, existing-analysis linked-graph checkboxes, 4 hidden ANOVA multiplicity variants, and toggle-back/option-gating gaps — all fixed & guarded except 4 controls kept enabled to preserve existing test contracts).
Checks: cargo test --locked across 4 crates: 2,569 passed, 0 failed, 6 ignored (untouched_dialogs_: 99/99 in 36.14s; full ui_shell_suite: 904/904, 6 ignored in 52.95s; full human_wf_suite: 118/118 in 20.03s; curvebook-i18n: 12/12 in 0.03s; curvebook-ui-state: 93/93 in 11.36s; curvebook-ui-egui --lib: 638/638 in 1.88s; curvebook-engine --lib: 161/161 in 0.69s; full core_suite: 643/643 in 26.67s); cargo clippy --locked -p curvebook-i18n -p curvebook-ui-state -p curvebook-ui-egui -p curvebook-engine --all-targets -- -D warnings: 0 warnings; cargo xtask ci quick --direct + local policy checks: 18/18 local checks passed (fmt, assets, brands, cleanroom, design-tokens, i18n 3918/3918, ui-commands, commands, schemas, layers, secrets, licenses parity, telemetry, screenshots --check, citations, version, pending --count, status); not run locally: actionlint, shellcheck, and cargo-deny (not installed in PATH; no workflow/script/dependency files modified) and docs-site (feature disabled locally).
Pull request: https://github.com/HauserGroup/curvebook/pull/738 (draft)
Decisions for you: 1. F9 (Change Data Analyzed…): When >=2 compatible tables exist, should opening Change Data Analyzed… keep pre-selecting another compatible table (fast-retarget UX explicitly asserted by aud09_49 in crates/ui-egui/src/dialogs_canvas/tests.rs:514-518), or pre-select the current source_sheet_id so untouched OK is a no-op?
Not done: F9 left as strict expected failure pending Decision #1; 4 ignored-control items kept enabled to preserve existing test contracts (MV CategoricalSummary size_uniform/size_variable per studio_and_footer.rs:3469-3495, CorrelationMatrix edit.corr.{all_pairs,heatmap} per stats_and_fit_modals.rs:3415-3428 & human_wf_13_18.rs:635-645, balanced RM edit.rm.df_{kenward_roger,satterthwaite} per form_ctx_parity.rs:284, and col.before_after summary per graph_and_app_modals.rs:134); GitHub CI runs actionlint/shellcheck/cargo-deny and the full workspace matrix.
Next class: honest-methods (same-everywhere already has open PR #742)
```
