# 2026-12-29 · honest-methods

**Now:** complete (all 6 steps finished; 82/82 confirmed bugs fixed, 4/4 historical bugs caught, 14 crates + all 10 `xtask` gates green, `classes.md` marked `guarded`, PR `#743` updated, temp worktrees & `/tmp` builds cleaned) · ended 17:39 · deadline 21:28
**So far:** Step 3 proof **4/4** (`CB-1855`, `CB-2030`, `CB-2034a/b`, `CB-2035`) · **82/82 confirmed bugs fixed** (`55 P1`, `26 P2`, `1 P3`; `F25` withdrawn oracle bug) · `honest_groups` **19/19** (3.22s) · `honest_models` **20/20** (1.11s) · `methods_report` **98/98** (5.43s) · `metamorphic_coherence` **8/8** (0.55s) · `curvebook-testkit` **112/112** (0.03s) · all 14 touched crates + clippy `-D warnings` + `rustfmt` + all 10 `xtask` gates PASS · PR `#743`
**Decisions for you:** none

## Log
- 14:28 Started (`2026-12-29T14:28:21+01:00`, deadline `2026-12-29T21:28:21+01:00`, 7 hours).
- 14:28 `origin/main` is `402f78d74` (`Add Info sheet creation, data-sheet pairing, and Navigator creator (R34.8) (#728)`). Note: CI on `main` (`52514092556`, https://github.com/HauserGroup/curvebook/actions/runs/52514092556) is currently RED (`CI / policy`, `CI / tests (3/4)`, `CI / tests (4/4)`, `Workspace CI gate` failed; `Pages` and `Search deploy` succeeded) — will not fold unrelated `main` fixes into this run.
- 14:28 Open `bugfix/run-*` PRs: 2 (`#738` `untouched-dialogs`, `#742` `same-everywhere`; user explicitly requested continuing with `honest-methods` with no PR limit).
- 14:28 Created worktree `.cb-worktrees/run-2026-12-29-honest-methods` on branch `bugfix/run-2026-12-29-honest-methods` from `origin/main`.
- 14:30 Launched 4 workers (`hm-prover`, `hm-checker`, `hm-groups-guard`, `hm-models-guard`) across isolated lane/proof worktrees.
- 14:35 `hm-prover` finished Phase 1: traced all 4 known bugs (`CB-1855` on `2b4a344b1`, `CB-2030`/`CB-2034`/`CB-2035` on `bb86c83f5`), sent API portability notes to the 3 guard builders, and pre-warmed `core_suite` + `curvebook-testkit` in both detached proof worktrees (`118s`, `120s`) and main run build folder `/tmp/cb-run-2026-12-29-hm` (`122s`).
- 14:50 `hm-groups-guard` committed `methods_report/honest_groups` (`55cf8dd83`, 12 tests / ~450 generated cases across 20 owned `AnalysisKind` variants + status variants; clippy 0 warnings; `cargo test --locked -p curvebook-engine --test core_suite -j 8 honest_groups` -> **5 passed, 7 failed in 3.05s**). Verified 9 real `honest-methods` bugs on today's `origin/main` (`F1`–`F9`).
- 14:51 `hm-models-guard` committed `methods_report/honest_models` (`bd4941ae4`, 11 tests across 13 owned `AnalysisKind` variants + 5 `ResultStatus` variants + graph/CLD/nested/dispersion captions; clippy 0 warnings; `cargo test --locked -p curvebook-engine --test core_suite -j 8 honest_models` -> **5 passed, 6 failed in 0.08s**). Found 14 failures: 1 duplicate of `F1` (`status-failed-nonlinear`) and 13 new real bugs (`F10`–`F22`).
- 14:52 `hm-checker` committed upgraded `check_methods_report_honesty` + `check_result_sheet_label_honesty` (`78e42ef74`, `crates/testkit/src/metamorphic/methods_honesty/*`; clippy 0 warnings; `cargo test --locked -p curvebook-testkit -j 8` -> **109 passed, 0 failed in 0.02s** + 1 doctest; `metamorphic_coherence` -> **8 passed, 0 failed in 0.54s**).
- 14:53 Integrated all three guard commits (`78e42ef74`, `55cf8dd83`, `bd4941ae4`) into `bugfix/run-2026-12-29-honest-methods` (`8c8890449`) and dispatched `hm-prover` for Step 3 historical proofs (`CB-1855` on `2b4a344b1`; `CB-2030`, `CB-2034`, `CB-2035` on `bb86c83f5`) + combined baseline run on today's `origin/main`.
- 14:58 **Step 3 Historical Proof PASSED (4/4 historical bugs caught with ZERO compiler adjustments!):**
  - Combined baseline on `8c8890449` (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-hm`): `clippy -p curvebook-testkit -p curvebook-engine --tests -- -D warnings` PASS (0 warnings, 31s); `curvebook-testkit` 109 + 1 doctest passed (0.03s); `metamorphic_coherence` 8 passed (0.54s); `honest_groups` 3 passed / 9 failed (3.22s); `honest_models` 3 passed / 8 failed (1.04s). Uncovered **6 additional real bugs on `origin/main`** (`F23`–`F28`) + 3 surgical false positives in `methods_honesty/` (dispatched back to `hm-checker` for immediate cleanup).
  - **Proof A (`2b4a344b1`, 0 compiler adjustments):** `curvebook-testkit` 108 + 1 doctest passed; `honest_groups` 3 passed / 9 failed (3.45s: `one_way_rm_reml_fallbacks_and_custom_families` 47 vs 5 on `main`, `one_way_anova_full_multiplicity_matrix` 325 vs 29 on `main`); `honest_models` 2 passed / 9 failed (1.10s, also caught small-*n* dispersion caption bug fixed in `350d33f6c`); `metamorphic_coherence` 8 passed.
    - **`CB-1855` CAUGHT** (0 hits on `8c8890449`): `[testkit:methods/table_header_dishonest]` (`OneWayFamily/kw_ctrl_0_unadj` & `friedman_ctrl_0_unadj`: header `Adjusted P` labels unadjusted P values as adjusted), `[testkit:methods/table_footnote_dishonest]` (`Correction: Dunn (controls FWER ... P values adjusted)`), `[unadjusted_labeled_adjusted_header]`, and `[multiplicity_label_mismatch]` on `friedman_sel_2_holm`.
  - **Proof B (`bb86c83f5`, 0 compiler adjustments):** `curvebook-testkit` 109 + 1 doctest passed; `honest_groups` 3 passed / 9 failed (3.35s: `factorial_anova_matrix` 41 vs 5, `one_way_anova_full_multiplicity_matrix` 293 vs 29, `one_way_rm_reml_fallbacks_and_custom_families` 30 vs 5, `multiple_row_t_tests_matrix` 92 vs 80); `honest_models` 2 passed / 9 failed (1.08s); `metamorphic_coherence` 8 passed.
    - **`CB-2030` CAUGHT** (0 hits on `8c8890449`): `[testkit:methods/ignored_formula_reported_as_used]` on `Factorial/2w_rm_reml_ar1_formula_main`, `2w_rm_classical_formula_main_only`, `2w_rm_reml_cs_type1_formula_main_only`.
    - **`CB-2034a` CAUGHT** (+12 hits vs `8c8890449`, 0 on `main`): `[testkit:methods/rationale_design_mismatch]` across all 6 `MultipleRowTTests/ratio_paired_flag_false/*` corrections × 2 scopes (`emitted welch_unpaired default rationale for a paired, equal-SD, or non-Welch analysis`).
    - **`CB-2034b` CAUGHT** (0 hits on `8c8890449`): `[testkit:methods/estimator_mismatch]` (`executed CompoundSymmetryReml (marginal/Type III tests) but methods report claims Type I (sequential) sums of squares`) and `[testkit:methods/effect_size_falsely_claimed]` (false `partial eta-squared` claim under REML).
    - **`CB-2035` CAUGHT** (+264 hits vs `8c8890449`, 0 on `main`): `[testkit:effect_size_omitted]` across `OneWay/{WelchAnova,BrownForsytheAndWelch,LognormalWelch,LognormalWelchBf}/*` and `OneWayFamily/welch_*` (`computed finite effect size eta-squared on the result sheet, but methods report omits it`).
- 15:01 Pushed `bugfix/run-2026-12-29-honest-methods` (`b9708e2b2`) and opened draft PR `#743`: https://github.com/HauserGroup/curvebook/pull/743.
- 15:02 Integrated `hm-checker`'s 3 surgical false-positive fixes (`bfa688c16` -> `a773f2e1f`) and launched Step 4 across 3 disjoint parallel fix lanes (`hm-groups-guard`, `hm-models-guard`, `hm-checker`) while `hm-prover` verified the clean baseline + re-proof on `a773f2e1f`.
- 15:05 `hm-prover` completed clean baseline + re-proof on `a773f2e1f`:
  - `origin/main` (`a773f2e1f`): `curvebook-testkit` 110 + 1 doctest passed (0.03s); `metamorphic_coherence` 8 passed (0.55s); `honest_groups` 4 passed / 8 failed (3.52s, 108 total violations, zero `.take(60)` truncation); `honest_models` 4 passed / 7 failed (1.05s, 36 total violations).
  - Clean re-proof confirmed **4/4 historical bugs** directly in stdout with zero false-positive noise (`2b4a344b1`: `honest_groups` 4/8 with `CB-1855` direct; `bb86c83f5`: `honest_groups` 4/8 with `CB-2030`, `CB-2034a` directly in stdout without truncation, `CB-2034b`, and `CB-2035` direct).
  - 100% accounting of all 144 baseline violations uncovered **1 new real bug (`F29`: `OneSampleWilcoxon` omits `Hodges-Lehmann`)** and reclassified **`F25`** as a 1-line oracle bug in `methods_honesty/multiplicity.rs:171` (both `km_sheet.rs` and `describe_models.rs` already agree!). Updated all 3 Step 4 lanes immediately.
- 15:14–15:17 All 3 disjoint Step 4 fix lanes landed with zero conflicts (`0ac65146c` Lane C `stats`/`fit`/`testkit`, `54203670b` Lane B `describe_models`/`describe_regression`/`describe`, `b7669e0f7` Lane A `lib`/`describe_groups`), fixing all 28 confirmed bugs (`F1`–`F24`, `F26`–`F29`) plus 11 sibling mismatches (survival unadjusted CLD caption, multi-column one-sample exact signed-rank unreachable-threshold footnote, KM pairwise FWER alpha, 1-cohort RMST wording, Cox PH non-nested LRT omission, GLM `QuasiPoisson` non-Poisson gating, ANOVA/ANCOVA/Nested/Run-Blocked/One-Sample effective FWER alpha).
- 15:21 **Step 4 Combined Verification PASSED 100% on `b7669e0f7`** (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-hm CARGO_INCREMENTAL=0`, `-j 8`):
  - `cargo clippy --locked -p curvebook-stats -p curvebook-fit -p curvebook-methods-report -p curvebook-testkit -p curvebook-engine --tests -j 8 -- -D warnings`: **PASS (0 warnings, 21s)**
  - `cargo test --locked -p curvebook-testkit -j 8`: **111 passed; 0 failed (0.03s run)**
  - `cargo test --locked -p curvebook-methods-report -j 8`: **19 passed; 0 failed (0.29s run)**
  - `cargo test --locked -p curvebook-stats -j 8`: **325 passed; 0 failed (37s)**
  - `cargo test --locked -p curvebook-fit -j 8`: **473 passed; 0 failed (12s)**
  - `cargo test --locked -p curvebook-engine --test core_suite -j 8 honest_groups`: **12 passed; 0 failed (4.03s run; 108 -> 0 violations)**
  - `cargo test --locked -p curvebook-engine --test core_suite -j 8 honest_models`: **11 passed; 0 failed (1.12s run; 36 -> 0 violations)**
  - `cargo test --locked -p curvebook-engine --test core_suite -j 8 methods_report`: **82 passed; 0 failed (6.46s run)**
  - `cargo test --locked -p curvebook-engine --test core_suite -j 8 metamorphic_coherence`: **8 passed; 0 failed (0.57s run)**
  - Historical re-check after `0ac65146c` oracle update: `2b4a344b1` (`testkit` 110/110, `CB-1855` CAUGHT) & `bb86c83f5` (`testkit` 111/111, `CB-2030`/`CB-2034a`/`CB-2034b`/`CB-2035` CAUGHT), 0 compiler adjustments.
- 15:22 Pushed Step 4 fixes to `origin/bugfix/run-2026-12-29-honest-methods` (`PR #743`) and launched Step 5 independent verification: fresh `hm-reviewer` + 2 fresh strictly blind searchers (`hm-blind-stats`, `hm-blind-ui`).
- 15:31–15:32 **Step 5 Round 1 independent review + strictly blind searches completed:**
  - `hm-reviewer` (`#109`): Caught **2 critical P1 regressions** introduced in Step 4 (`F30` Logistic GLM separation firing on 100% of healthy fits; `F31` SimpleLogistic separation firing on 100% of healthy fits), 3 Step 4 edge bugs (`F32`–`F34`), 4 P1 + 4 P2 + 3 P3 missed siblings (`F35`–`F38`, `F47`, `F52`), and 7 oracle/guard loopholes (including obsolete literal in `regression_glm.rs:431`, missing healthy-fit converse checks, and `effects_and_params.rs:513-521` `allowed_alphas` masking `F3`). `AGENTS.md` compliance PASS.
  - `hm-blind-ui` (`#110`): Strictly blind audit of `fit*`, `transform*`, `monte-carlo`, `chart*`, `render`, `doc`, `svg`, `pdf`, `ui-egui`, `methods-report` found **18 verified bugs** (`11 P1`, `5 P2`, `2 P3`) -> logged as `F41`, `F53`–`F59`.
  - `hm-blind-stats` (`#111`): Strictly blind audit of `methods-report`, `stats*`, `doc`, `engine` found **22 verified bugs** (`16 P1`, `5 P2`, `1 P3`) -> deduplicated & logged as `F35`–`F52`.
- 15:36 Dispatched Step 5 Fix + Guard-Hardening Wave across 4 strictly disjoint lanes (`hm-checker` `testkit`/`doc`/`stats*`, `hm-groups-guard` `methods-report` lib/results/accounting/groups + `honest_groups`, `hm-models-guard` `methods-report` models/regression/describe + `honest_models`, `hm-chart-fixer` `chart-core`/`chart` + `honest_models/captions.rs`).
- 15:50–16:07 All 4 disjoint Step 5 fix + guard-hardening lanes landed with ZERO merge conflicts (`4ea675c2a` Lane 1, `63adc5c1c` Lane 3, `3775f6ae0` Lane 2, `a0824e58e` Lane 4). Two transparent existing-test fixture/expectation updates documented:
  - `crates/methods-report/src/tests.rs:631`: `MultiplicityMethod::None` was previously grouped with `[TukeyHsd, GamesHowell, Scheffe]` asserting the old `F38` bug `"Bonferroni FWER adjustment"` (while `km_sheet.rs:1095,1135` executes `None` unadjusted); updated `None` to assert `"without multiplicity adjustment"`, keeping `"Bonferroni FWER adjustment"` asserted for `[TukeyHsd, GamesHowell, Scheffe]`.
  - `crates/chart/tests/chart_suite/scene_fidelity.rs:107-111`: synthetic FWER `TukeyHsd` test fixture (`stars_reflect_effective_alpha`, written pre-`CB-1254`) set `anova.multiplicity.threshold = 0.01` while leaving `spec.confidence_level` at default `95%`; set `spec.confidence_level` to match `1.0 - threshold` while keeping every assertion identical.
- 16:18 **Step 5 Full Cross-Crate Verification (`a0824e58e`, `CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-hm CARGO_INCREMENTAL=0`, `-j 8`):**
  - Clippy (all 12 touched crates + `--tests`, `-D warnings`): **PASS (0 warnings, 25s)**
  - `curvebook-testkit`: **112 passed** · `curvebook-doc`: **244 passed** · `curvebook-stats-core`: **40 passed** · `curvebook-stats`: **325 passed** · `curvebook-stats-anova`: **143 passed** · `curvebook-stats-survival`: **52 passed** · `curvebook-stats-multivariate`: **54 passed** · `curvebook-fit`: **473 passed** · `curvebook-chart-core`: **116 passed** · `curvebook-chart`: **381 passed** · `curvebook-methods-report`: **19 passed**
  - `curvebook-engine --test core_suite`: `honest_groups` **16/16 PASS (3.20s)** · `honest_models` **14/14 PASS (1.09s)** · `methods_report` **89/89 PASS (5.38s)** · `metamorphic_coherence` **8/8 PASS (0.55s)** · full `core_suite`: **678 passed; 1 failed** (sole failure is pre-existing `docs/commands.md` drift on `table.fillSeries` from base commit `402f78d74`; 0 files touched in `cmd/` or `docs/commands.md`).
  - `rustfmt --check` (all 64 changed `.rs` files): **PASS (0 diffs)**; `xtask` gates `cleanroom`, `brands`, `secrets`, `telemetry`, `ui-commands --check`, `citations`, `version`, `screenshots --check`, `status`: **ALL PASS**.
  - `cargo xtask layers` flagged 3 forbidden `#[allow(clippy::too_many_arguments)]` attributes (`multiplicity_tab.rs:237`, `options_and_formula.rs:100`, `describe_models/multivariate.rs:341`).
  - Final historical re-proof with hardened `a0824e58e` guards: `curvebook-testkit` 0 compiler adjustments (`2b4a344b1` 111/111, `bb86c83f5` 112/112); `honest_groups` 3 post-`bb86` struct-literal field removals in new `step5_regressions.rs` only (0 assertion changes); **4/4 historical bugs (`CB-1855`, `CB-2030`, `CB-2034a`, `CB-2034b`, `CB-2035`) remain CAUGHT**.
- 16:21 Fixed all 3 `too_many_arguments` items (`c5750dc86`, `5ca0e3e8d`) -> `cargo xtask layers`: **PASS** (`all 45 workspace packages satisfy L0..L7 dependency rules, source hygiene, and file-size caps`, 17s).
- 16:22 Pushed all Step 5 fixes to `PR #743` and launched **Step 5 Round 2** (fresh `hm-reviewer-2` + fresh strictly blind `hm-blind-round2`).
- 16:32–16:38 **Step 5 Round 2 independent review + strictly blind search completed:**
  - `hm-reviewer-2` (`#130`): Caught **4 P1s** (`F60` Volcano `"unadjusted".contains("adj")` regression, `F61` healthy Logistic GLM `ProfileLikelihood`+`RobustSandwich` `"without separation"` footnote still tripping `F30`, `F62` `MultipleRowTTests` FWER `Raw P` stars disagreeing between `ResultSheet` and `FullReport`, `F63` inverted `ReportAll` + `Status: Ambiguous` & false `DF = 0` on non-converged nonlinear fits), **2 P2s** (`F70` cross-lane `F41`/`F42` oracle mismatches, `F71` dead `lookup_scalar` NaN check / `Dirty` paired KM / MI `Label` columns), and **1 P3** (XY X-only small-`n` label). Verified both existing-test alignments (`tests.rs:631`, `scene_fidelity.rs:107-111`) and `AGENTS.md` compliance clean.
  - `hm-blind-round2` (`#131`): Audited 70+ production files strictly blind and verified **23 bugs** (`6 P1`, `11 P2`, `6 P3`), deduplicated into `F62`, `F64`–`F69`, `F72`–`F80` (notably Cumming `CliffsDelta` plotting raw median difference on separated groups, `XyTable` off-by-one column naming across GLM/PCR/MI/Passing–Bablok, 3-way `GroupedTable` `three_way_rm_factors` with `repeated_measures: None`, `TwoFactorFamilies` claiming marginal families, Power `TwoProportions` `CohensH` continuity correction, Fleiss' Kappa conditional kappas, Volcano non-`MultipleRowTTests` threshold line, horizontal EstimationPlot ignoring `YuenT`/`PairedSignTest`/`ShiftFunction`, incompatible multi-series dispersion subtitle, and FDR `Raw P` star mismatch).
- 16:40 Dispatched Step 5 Round-2 Fix & Guard Wave (`F60`–`F80`) across 4 strictly disjoint lanes (`hm-checker`, `hm-groups-guard`, `hm-models-guard`, `hm-chart-fixer`).
- 16:49–17:00 All 4 Round-2 fix & guard lanes landed with ZERO merge conflicts (`a4e79f409` Lane 1, `a58759825` Lane 2, `735777b03` Lane 4, `6ae43d8e2` testkit Gelman–Carlin disclosure exemption, `cb72a0223` Lane 3). One transparent existing-test wording alignment documented:
  - `crates/engine/tests/core_suite/advanced_stats_workflows.rs:473,484`: updated old `F67` misdescription `"two-factor marginal families"` to `"one family per varying factor"` (plus asserting `!contains("marginal families")`), matching `factorial_families.rs:984` (`run_factor_slice_families(..., per_slice: false)`) and preserving the targeted vs untargeted family contract. Zero existing stats tests modified for `F62` (`contracts_and_guards.rs:458` and `anova_strata_and_lsmeans.rs:311` kept untouched by aligning `results.rs` directly).
- 17:07 **Step 5 Round-2 Full Cross-Crate Verification PASSED 100% on `cb72a0223`** (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-hm CARGO_INCREMENTAL=0`, `-j 8`):
  - Clippy (all 14 touched crates + `--tests`, `-D warnings`): **PASS (0 warnings, 28s)**
  - `curvebook-testkit` **112/112** · `curvebook-doc` **245/245** · `curvebook-stats-core` **40/40** · `curvebook-stats` **325/325** · `curvebook-stats-anova` **143/143** · `curvebook-stats-survival` **52/52** · `curvebook-stats-categorical` **46/46** · `curvebook-stats-power` **29/29** · `curvebook-stats-multivariate` **54/54** · `curvebook-fit` **473/473** · `curvebook-chart-core` **116/116** · `curvebook-chart` **381/381** · `curvebook-methods-report` **19/19**
  - `curvebook-engine --test core_suite`: `honest_groups` **18/18 (3.20s)** · `honest_models` **20/20 (1.11s)** · `methods_report` **97/97 (5.44s)** · `metamorphic_coherence` **8/8 (0.54s)** · `advanced_stats_workflows` **7/7 (0.11s)** · full `core_suite`: **686 passed; 1 failed** (sole failure remains pre-existing `402f78d74` base drift `docs_commands_md_matches_engine_registry`).
  - `rustfmt --check` (all 75 changed `.rs` files): **PASS (0 diffs)**; ALL 10 `xtask` gates (`layers`, `cleanroom`, `brands`, `secrets`, `telemetry`, `ui-commands --check`, `citations`, `version`, `screenshots --check`, `status`): **PASS**.
  - Final historical proof with `cb72a0223` oracle (`0` compiler edits): `2b4a344b1` (`testkit` 111/111, `CB-1855` CAUGHT) & `bb86c83f5` (`testkit` 112/112, `CB-2030`/`CB-2034a`/`CB-2034b`/`CB-2035` ALL CAUGHT).
- 17:08 Pushed Round-2 fixes to `PR #743` and launched **Step 5 Round-3 final diff review** (`hm-reviewer-3`) on `048803c41..cb72a0223` before Step 6 handover.
- 17:17 **Step 5 Round-3 final diff review (`#151`) completed:** Verified `F60`–`F62`, `F64`–`F76`, `F79`, `F80`, `advanced_stats_workflows.rs:473,484`, and `AGENTS.md` compliance **PASS**, while catching **3 surgical items** (`F81` P1 `MultipleRowTTests` `ColumnTable` truncated to `0..2` in `scope.rs`/`accounting.rs`, `F82` P2 separated/non-converged Cox PH with `>= 3` events falsely blaming `< 3` events for omitted Schoenfeld tests, `F83` P2 non-converged `NonlinearRegression` with `DF > 0` claiming profile/Wald CIs ran) plus 3 minor P3s (`scope.rs` GLM `XyTable`, `multivariate.rs` NB2 `"null model"`, `volcano_ba.rs` secondary `"unadjusted p"`).
- 17:18 Dispatched surgical Round-3 fixes across all 4 disjoint lanes (`hm-checker`, `hm-groups-guard`, `hm-models-guard`, `hm-chart-fixer`).
- 17:22–17:23 All 4 Round-3 surgical fixes landed cleanly (`1597018cd`, `bfef3d766`, `42f9266a1`, `020299417`). `hm-prover` verified `020299417` 100% GREEN (`clippy` 14 crates 0 warnings, `curvebook-doc` 246/246, `curvebook-chart` 381/381, `curvebook-methods-report` 19/19, `honest_groups` 19/19, `honest_models` 20/20, `methods_report` 98/98, `metamorphic_coherence` 8/8, `core_suite` 687/688 with sole pre-existing `402f78d74` `docs_commands_md_matches_engine_registry`, `rustfmt` 75 files 0 diffs, all 10 `xtask` gates PASS).
- 17:28 **Step 5 Round-4 final sign-off review (`hm-reviewer-4`, `#162`)** certified `F81` (`scope.rs`), `F83`, NB2, `volcano_ba.rs`, and `AGENTS.md` PASS while catching 2 tiny remaining items: `describe_models/mod.rs:557` (`fl.contains("non-estimable")` matching `cox_sheet.rs:108`'s Schoenfeld footnote on healthy converged `< 3`-event Cox fits) and `accounting.rs` missing `XyTable` GLM parity with `scope.rs`.
- 17:32–17:34 Fixed both Round-4 items + added converged 2-event Cox PH & 2-Y `XyTable` GLM regression guards (`a0681d945`, `ad3807b8f`), and marked `honest-methods` as `guarded` in `docs/audit/classes.md` (`1c3ba8b8b`).
- 17:38 **Final Sign-Off Verification PASSED 100% on `1c3ba8b8b`** (`78 files changed, 22585 insertions(+), 2038 deletions(-)` vs `402f78d74`):
  - Clippy (all 14 touched crates + `--tests`, `-D warnings`): **PASS (0 warnings, 14s)**
  - `curvebook-methods-report` **19/19** (0.29s) · `honest_groups` **19/19** (3.22s) · `honest_models` **20/20** (1.11s) · `methods_report` **98/98** (5.43s) · `metamorphic_coherence` **8/8** (0.55s) · full `core_suite` **687 passed; 1 failed** (sole pre-existing `402f78d74` `docs_commands_md_matches_engine_registry`).
  - `rustfmt --check` (all 75 changed `.rs` files): **PASS (0 diffs)**; all 10 `xtask` gates (`layers`, `cleanroom`, `brands`, `secrets`, `telemetry`, `ui-commands --check`, `citations`, `version`, `screenshots --check`, `status`): **PASS**.
- 17:38–17:39 **Step 6 Handover:** Removed both proof worktrees, all 4 temporary lane worktrees, and all `/tmp/cb-run-2026-12-29-hm*` build folders (zero branches deleted), updated PR `#743` body via REST API, committed & pushed final report, and printed verbatim final report.
- 18:01 **Post-`/grill-me` rebase onto green `origin/main` (`f039324f5`):** Resolved the single 1-line `docs/audit/classes.md` conflict (`same-everywhere` from `#742` + `honest-methods`), re-verified `xtask commands --check` (153 commands), `layers` (45 packages), `cleanroom`, `brands`, `secrets`, 14-crate `clippy -D warnings` (0 warnings), `testkit` (112/112), `methods-report` (19/19), and full `curvebook-engine --test core_suite`: **699 passed; 0 failed; 0 ignored** (27.96s), pushed with `--force-with-lease`, and marked PR `#743` ready for review.

## Findings

### F1: `ReportScope::FullReport` on a `Failed` ResultSheet falsely claims the analysis was performed
- **Severity:** `P1` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/lib.rs` (`append_methods_section`)
- **What the user sees:** Generating a Full Report (`plain`/`markdown`/`latex`) on a `Failed` result sheet (e.g., empty two-group comparison) writes that the test `"was performed"` and effect sizes `"were computed"` instead of disclosing failure (`CB-112`).
- **Smallest case:** Run `TwoGroupComparison` (or `NonlinearRegression`) on an invalid/empty table (`ResultStatus::Failed`) -> generate `ReportScope::FullReport`.

### F2: `ReportScope::Methods` on a `FrozenStale` ResultSheet omits staleness disclosure
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/lib.rs` (`build_manuscript_methods_blocks`)
- **What the user sees:** Freezing a result sheet and editing its source table sets `ResultStatus::FrozenStale`, but the methods text omits any out-of-date / stale disclosure (only `ResultStatus::Dirty` is disclosed).
- **Smallest case:** Run `OneWayAnova` -> `sheet.freeze` -> `table.setCell` -> generate `ReportScope::Methods`.

### F3: Post-hoc FWER `alpha` mismatch in `OneWayAnova` and `FactorialAnova` methods text
- **Severity:** `P1` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`describe_multiplicity_runs`) & `correlation.rs` (`effective_multiplicity_spec`)
- **What the user sees:** When `confidence` is `99%` (`alpha = 0.01`) and `mult.threshold` is `0.05`, the engine and multiplicity footnote execute FWER post-hoc (Tukey) at `effective_significance_alpha = 0.01`, while the methods text prints raw `mult.threshold` (`familywise alpha = 0.05`). (Sibling fixes also aligned ANCOVA, Nested, Run-Blocked, One-Sample, and KM FWER alpha.)
- **Smallest case:** Run `OneWayAnova` or `FactorialAnova` with 99% confidence and Tukey (`threshold = 0.05`) -> compare table footnote vs methods text.

### F4: Single-cohort `KaplanMeier` falsely claims Mantel-Cox log-rank comparison ran
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** A single-cohort Kaplan–Meier analysis has no curve comparison output, yet the methods text unconditionally states `"Survival curves were compared via Mantel-Cox log-rank test..."`.
- **Smallest case:** Run `Survival` (`KaplanMeier`) on a 1-cohort survival table -> generate methods text.

### F5: 2-cohort `KaplanMeier` with `trend_test: true` falsely claims `"log-rank test for trend"` ran
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** Requesting `trend_test: true` on a 2-cohort Kaplan–Meier table skips the trend test (requires `>= 3` cohorts), yet the methods text claims the log-rank test for trend was performed.
- **Smallest case:** Run 2-cohort `KaplanMeier` with `trend_test: true` -> generate methods text.

### F6: 3-cohort `KaplanMeier` with `ratio_median_ci: true` falsely claims median-survival ratio CI was computed
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** Median-survival ratio CI is only computed for 2 cohorts, yet on a 3-cohort table with `ratio_median_ci: true` the methods text unconditionally claims it was computed.
- **Smallest case:** Run 3-cohort `KaplanMeier` with `ratio_median_ci: true` -> generate methods text.

### F7: `Manova` methods text omits `Eta squared` effect sizes displayed in its univariate ResultTab
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/correlation.rs` (`describe_manova`)
- **What the user sees:** MANOVA computes and displays per-response `"Eta squared"` in its univariate result tab, but the methods text omits it (`CB-2035` sibling).
- **Smallest case:** Run `Manova` on a 2-response table -> compare univariate tab vs methods text.

### F8: `TwoGroupComparison` (`WilcoxonSignedRank`) omits `Rank-biserial r` displayed in its ResultTab
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs` (`describe_two_group`)
- **What the user sees:** Wilcoxon signed-rank computes and displays `"Rank-biserial r (descriptive)"` on its result tab, but `describe_two_group` omits it (`CB-2035` sibling).
- **Smallest case:** Run `TwoGroupComparison` (`WilcoxonSignedRank`) -> compare result tab vs methods text.

### F9: `OneWayAnova` (`Friedman`) omits executed `AsymptoticChiSquare` P-value method in methods text
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`describe_one_way_anova`)
- **What the user sees:** Friedman test records `RuntimePValueMethod::AsymptoticChiSquare`, but `describe_one_way_anova` ignores `res.runtime_p_value_method()` for Friedman (unlike Kruskal–Wallis).
- **Smallest case:** Run `OneWayAnova` (`Friedman`) -> compare `res.runtime_p_value_method()` vs methods text.

### F10: CLD caption omits unadjusted disclosure on Kruskal–Wallis + Fisher's LSD
- **Severity:** `P1` · **State:** fixed (`0ac65146c`)
- **Location:** `crates/stats/src/cld.rs` (`describe_cld_source` / `format_cld_caption`)
- **What the user sees:** Kruskal–Wallis with `FisherLsd` executes uncorrected Dunn's rank-sum comparisons (`Unadjusted P`), yet the CLD graph caption prints `"Dunn's rank-sum test, α = 0.05"` with no unadjusted/unprotected disclosure. (Sibling fixes also aligned Friedman unadjusted Dunn's and unadjusted Survival pairwise log-rank CLD captions.)
- **Smallest case:** Run Kruskal–Wallis + `FisherLsd` -> generate CLD caption via `format_cld_caption`.

### F11: `NonlinearRegression` `plot_function_only` lead sentence falsely claims CIs and P values
- **Severity:** `P1` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/lib.rs` (`build_analysis_lead_runs`)
- **What the user sees:** The lead sentence claims `"reporting 95% confidence intervals and P values"` immediately before stating `"without fitting to data (no parameters were estimated and no confidence intervals were computed)"`.
- **Smallest case:** Run `NonlinearRegression` with `plot_function_only: true` -> generate `FullReport` or `Methods`.

### F12: `NonlinearRegression` `plot_distribution` lead sentence falsely claims CIs and P values
- **Severity:** `P1` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/lib.rs` (`build_analysis_lead_runs`)
- **What the user sees:** For a deterministic theoretical PDF grid (`plot_distribution`), the lead sentence falsely claims `"reporting 95% confidence intervals and P values"`.
- **Smallest case:** Run `NonlinearRegression` with `plot_distribution` -> generate `FullReport` or `Methods`.

### F13: `NonlinearRegression` manuscript scope omits `relational_constraints`
- **Severity:** `P2` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_regression/{mod.rs,rules.rs}` (`describe_nonlinear_regression_manuscript`)
- **What the user sees:** `FullReport` reports parameter relational constraints (e.g. `KFast > KSlow`), while `ReportScope::Methods` drops them completely.
- **Smallest case:** Run 2-phase decay `NonlinearRegression` with `KFast > KSlow` relational constraint -> generate `ReportScope::Methods`.

### F14: `FractionOfTotal` on continuous floats falsely claims Wilson binomial CIs were computed
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe.rs` (`describe_fraction_of_total`)
- **What the user sees:** On non-integer data, CI cells are all `Empty` (tab footnote notes CIs are omitted), yet the methods text unconditionally claims Wilson (1927) 95% CIs were computed.
- **Smallest case:** Run `FractionOfTotal` with Wilson CIs on continuous floats -> compare result tab vs methods text.

### F15: `Transform::Math` with `PharmacologyTransformPreset` reports `(X: none; Y: none)` alongside Lineweaver–Burk
- **Severity:** `P2` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe.rs` (`describe_transform`)
- **What the user sees:** Methods text prints `"Mathematical table transformation (X: none; Y: none) ... Lineweaver-Burk (1/X, 1/Y)."` even though the preset transforms both X and Y.
- **Smallest case:** Run `Transform::Math` with `PharmacologyTransformPreset::LineweaverBurk` -> generate methods text.

### F16: Covariance-matrix PCA (`standardize: false`) hardcodes `"Kaiser criterion (eigenvalue >= 1)"`
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_multivariate`)
- **What the user sees:** Unstandardized covariance-matrix PCA retains components with eigenvalue >= `trace(Cov) / p` (`pca.rs:237`), yet methods prose hardcodes `"Kaiser criterion (eigenvalue >= 1)"`.
- **Smallest case:** Run `Multivariate::Pca` with `standardize: false` and Kaiser retention -> generate methods text.

### F17: GLM Linear with collinear/aliased predictors omits aliasing disclosure
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** `ResultSheet` marks a collinear predictor `"Aliased"` with a collinearity checklist warning, yet the methods text lists it with no aliasing/rank-deficiency disclosure.
- **Smallest case:** Run `GeneralizedLinearModel` (Linear) with an exact collinear predictor -> generate methods text.

### F18: GLM Linear and Poisson with non-nested reduced formula falsely claim Extra-SS F / LRT ran
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** `glm-nested-comparison` omits the F/LRT (`NaN` + `"not nested"` footnote), yet methods prose unconditionally claims the reduced model was compared via Extra-SS F or LRT. (Sibling fix also aligned Cox PH non-nested LRT omission.)
- **Smallest case:** Run Linear or Poisson GLM with a non-nested reduced formula -> generate methods text.

### F19: Non-Logistic GLM with `classification_cutoff` prints logistic classification cutoff prose
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** Setting `classification_cutoff` on Multiple Linear Regression prints `"Logistic classification used probability cutoff ..."` in the methods text. (Sibling fix also gated `QuasiPoisson` dispersion wording strictly on Poisson.)
- **Smallest case:** Run Linear GLM with `classification_cutoff` populated -> generate methods text.

### F20: Logistic GLM with separation (ridge safeguard) omits separation disclosure
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** `glm-logistic-params` footnote and checklist record separation and the ridge safeguard, yet methods prose describes unpenalized IRLS with no mention of separation.
- **Smallest case:** Run Logistic GLM on separable data -> generate methods text.

### F21: Quasi-Poisson GLM nested comparison mislabels Quasi-F and Delta QAICc as Extra-SS F / LRT and Delta AICc
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** `glm-nested-comparison` computes Quasi-F and Delta QAICc, yet methods prose hardcodes `"Extra-SS F or likelihood-ratio deviance test and Delta AICc"`.
- **Smallest case:** Run Quasi-Poisson GLM with a nested reduced formula -> generate methods text.

### F22: Negative Binomial (NB2) GLM hitting Poisson limit omits Poisson-limit fallback disclosure
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_glm`)
- **What the user sees:** `ResultSheet` records `Poisson limit reached = 1.0` (`theta -> inf`, `SE(theta)` omitted), yet methods prose states `"reporting theta with SE"` with no Poisson-limit fallback disclosure.
- **Smallest case:** Run NB2 GLM on equidispersed/underdispersed count data hitting the Poisson limit -> generate methods text.

### F23: `MultipleRowTTests` unadjusted (`None` / `FisherLsd`) row label calls unadjusted *P* `"Minimum adjusted P / q"`
- **Severity:** `P1` · **State:** fixed (`0ac65146c`)
- **Location:** `crates/stats/src/two_group/sheet/bland_altman.rs` (+ sibling `one_sample.rs`)
- **What the user sees:** `multiple-row-summary` hardcodes row label `"Minimum adjusted P / q"` even when multiplicity correction is `None` or `FisherLsd` (`CB-1855` sibling). (Sibling fix also aligned multi-column exact signed-rank unreachable-threshold footnote in `one_sample.rs`.)
- **Smallest case:** Run `MultipleRowTTests` with `MultiplicityMethod::None` or `FisherLsd` -> inspect `multiple-row-summary` tab.

### F24: `NonlinearRegression` `curve_parameter_contrasts` unconditionally labels P column `"Adjusted P"`
- **Severity:** `P1` · **State:** fixed (`0ac65146c`)
- **Location:** `crates/fit/src/result/aux_tabs.rs` (`append_parameter_contrasts_tab`)
- **What the user sees:** Curve-parameter contrast tables hardcode `"Adjusted P"` even for `Unadjusted` contrasts and `BenjaminiHochberg` FDR (should reflect unadjusted *P* vs FDR *q*, `CB-1855` sibling).
- **Smallest case:** Run `NonlinearRegression` with `curve_parameter_contrasts` using `Unadjusted` or `BenjaminiHochberg` -> inspect contrasts tab headers.

### F25: ~~`KaplanMeier` 3-cohort all-pairs `TamhaneT2` fallback mismatch~~ (Withdrawn — 1-line oracle bug)
- **Severity:** `P3` · **State:** withdrawn — oracle fixed (`0ac65146c`)
- **Location:** `crates/testkit/src/metamorphic/methods_honesty/multiplicity.rs:171`
- **What actually happened:** Both `crates/stats-survival/src/survival/sheet/km_sheet.rs:941-942` and `crates/methods-report/src/describe_models.rs:394,446-453` already agree (`TamhaneT2` -> `Sidak` when targeted, `Bonferroni` for all-pairs). Fixed the missing `&& targeted` check in `multiplicity.rs:171`.

### F26: `TwoGroupComparison` parametric bootstrap omits `Cliff's delta` displayed on the bootstrap tab
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs` (`append_two_group_bootstrap_description`)
- **What the user sees:** Parametric bootstrap (`Welch`, `Lognormal`) computes and displays finite `"Cliff's delta"` on the bootstrap tab, but `describe_two_group` omits it (`CB-2035` sibling).
- **Smallest case:** Run `TwoGroupComparison` (`Welch` or `Lognormal`) with bootstrap enabled -> compare bootstrap tab vs methods text.

### F27: `SimpleLogisticRegression` with separation falsely claims `"DeLong ROC AUC"`
- **Severity:** `P1` · **State:** fixed (`54203670b`)
- **Location:** `crates/methods-report/src/describe_regression/curves.rs` (`describe_simple_logistic`)
- **What the user sees:** Under complete separation, finite ROC AUC is omitted from the result sheet, yet `describe_simple_logistic` unconditionally states `"DeLong ROC AUC"` was computed.
- **Smallest case:** Run `SimpleLogisticRegression` on completely separable data -> compare result sheet vs methods text.

### F28: `MultipleRowTTests` `Lognormal` + `paired: true` label drift (`"Ratio paired t test"` vs `"lognormal paired t-tests"`)
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs` (`describe_multiple_row_tests`)
- **What the user sees:** The result sheet labels the executed family `"Ratio paired t test"`, whereas `describe_multiple_row_tests` describes it as `"lognormal paired t-tests"` without matching `"ratio paired"` wording.
- **Smallest case:** Run `MultipleRowTTests` with `Lognormal` and `paired: true` -> compare result sheet family label vs methods text.

### F29: `TwoGroupComparison` (`OneSampleWilcoxon`) omits `Hodges-Lehmann` pseudomedian displayed on its ResultTab
- **Severity:** `P2` · **State:** fixed (`b7669e0f7`)
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs` (`describe_two_group`)
- **What the user sees:** One-sample Wilcoxon signed-rank (exact and asymptotic) computes and displays a finite `"Hodges-Lehmann"` pseudomedian on its result tab, but `describe_two_group` omits it (`CB-2035` sibling).
- **Smallest case:** Run `TwoGroupComparison` (`OneSampleWilcoxon`) -> compare result tab vs methods text.

### F30: Step 4 regression (`F20`) — every healthy Logistic GLM falsely claims separation & ridge safeguard
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** Healthy converged Logistic GLMs emit `ChecklistStatus::Info` `"Logistic separation & calibration"` (`"without separation"`), tripping `assumption.contains("separation")` and falsely claiming complete separation + ridge safeguard on 100% of healthy Logistic GLMs.
- **Smallest case:** Any converged, non-separated Logistic GLM -> generate methods text.

### F31: Step 4 regression (`F27`) — every healthy `SimpleLogisticRegression` falsely claims separation
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe_regression/curves.rs`
- **What the user sees:** `SimpleLogisticSeparation::None.label()` returns `"None (overlap; finite MLE exists)"`, failing `!txt.eq_ignore_ascii_case("None")` and claiming separation on 100% of healthy fits.
- **Smallest case:** Any healthy, non-separated `SimpleLogisticRegression` -> generate methods text.

### F32: `FractionOfTotal` (`F14`) falsely claims omitted CIs on trailing blank cells of unequal-length integer tables
- **Severity:** `P2` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe.rs`
- **What the user sees:** Blank rows in unequal-length integer tables increment `omitted_ci`, falsely claiming CIs were omitted on non-integer/averaged cells.
- **Smallest case:** Unequal-length integer `ColumnTable` with `FractionOfTotal` + Wilson CIs.

### F33: `KaplanMeier` (`F6`) claims median-survival ratio CI when ratio is finite but CI is open-ended/empty
- **Severity:** `P2` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** When both cohorts reach 50% survival but one has an open-ended Brookmeyer–Crowley median CI, prose claims `"with confidence interval"` despite an empty CI cell.
- **Smallest case:** 2-cohort KM with finite medians and open-ended median CI + `ratio_median_ci: true`.

### F34: Missing `clean_alpha_cutoff` in KM pairwise & curve-contrast prose emits float dust at `99.9%` CI
- **Severity:** `P2` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`, `crates/methods-report/src/describe_regression/mod.rs`
- **What the user sees:** Lead prints `alpha = 0.001` while KM pairwise / curve-contrast prose prints `alpha = 0.0009999999999999432`.
- **Smallest case:** 3-cohort KM or nonlinear curve contrasts at `confidence_level = 99.9%`.

### F35: `FullReport` `"Stored Results Summary"` recomputes significance stars at wrong alpha/threshold
- **Severity:** `P1` · **State:** fixed (`3775f6ae0`, caught independently by `hm-reviewer` & `hm-blind-stats`)
- **Location:** `crates/methods-report/src/results.rs`
- **What the user sees:** Rewrites stored stars using raw `mult.threshold` instead of `effective_significance_alpha` (marking `0.025 (*)` next to `Significant: No` at 99% CI) and omits `TwoGroupComparison` multi-column one-sample FDR threshold (marking `q = 0.08 (ns)` next to `Significant: Yes` at `Q = 0.10`).
- **Smallest case:** 99% CI Tukey ANOVA (`adj_p = 0.025`) or 3-col `OneSampleT` BH `Q = 0.10` (`q = 0.08`) -> `ReportScope::FullReport`.

### F36: `MultipleRowTTests` threshold & family self-contradiction (`SP8.6` footnote, `Raw P` stars, report lead, ignored `control_column`)
- **Severity:** `P1` · **State:** fixed (`4ea675c2a` & `3775f6ae0`, caught independently by `hm-reviewer` & `hm-blind-stats`)
- **Location:** `crates/stats/src/two_group/sheet/bland_altman.rs`, `crates/stats-core/src/multiplicity_tab.rs`, `crates/methods-report/src/lib.rs`
- **What the user sees:** `MultipleRowTTests` executes at `mr.multiplicity.threshold` (threshold-screening analysis), yet `SP8.6` footnote and report lead print `confidence_level.alpha()`, `Raw P` stars use `conf.alpha()` while `Unadjusted P` uses `threshold`, and ignored `control_column` prints `"Family: treatment vs. control"`.
- **Smallest case:** `MultipleRowTTests` at `Pct99` with `HolmBonferroni`/`None` (`threshold = 0.05`) or `control_column = Some(0)`.

### F37: Unstructured RM small-sample shrinkage fallback falsely claimed as Cholesky REML + KR/Satterthwaite df
- **Severity:** `P1` · **State:** fixed (`4ea675c2a` & `3775f6ae0`, caught independently by `hm-reviewer` & `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_groups/{anova.rs,factorial.rs}`, `crates/stats-anova/src/sheet/one_way/rm.rs`, `crates/doc/src/analysis/assumptions.rs`
- **What the user sees:** Tabs explicitly state `"(Shrinkage Fallback; REML Not Fitted)"` and omit KR/Satterthwaite df, yet methods prose and the one-way checklist still claim Cholesky REML + KR/Satterthwaite df.
- **Smallest case:** 1-way or factorial RM ANOVA (`Unstructured`, `mixed_effects_reml = true`) with `n = 2` subjects across `k = 4` levels.

### F38: `append_survival_scoped_adjustment` maps `MultiplicityMethod::None` to `"Bonferroni FWER adjustment"`
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-reviewer`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** Scoped `KaplanMeier` (`selected_pairs` or `control_column`) with `MultiplicityMethod::None` on a `Dirty`/pre-execution sheet prints `"used Bonferroni FWER adjustment"`.
- **Smallest case:** `Dirty` scoped `KaplanMeier` with `MultiplicityMethod::None`.

### F39: `RatioPairedT` result-sheet row labels mislabel natural-log ratio statistics as arithmetic differences `(A - B)`
- **Severity:** `P1` · **State:** fixed (`4ea675c2a`, caught by `hm-blind-stats`)
- **Location:** `crates/stats/src/two_group/sheet/populate.rs`
- **What the user sees:** Computes mean/CI/SD on `ln(A/B)` and pairing `r` on `(ln A, ln B)` but labels rows `"Mean of differences (A - B)"`, `"{pct}% CI of difference"`, `"SD of differences"`, and `"Pairing correlation (r)"`.
- **Smallest case:** `TwoGroupComparison` with `TwoGroupMethod::RatioPairedT`.

### F40: `OneWayAnova` (`KW`/`Friedman`/`TrimmedMeans`) & `KaplanMeier` with `Dunnett { control_column }` drop `control_column` in `SP8.6` footnote
- **Severity:** `P1` · **State:** fixed (`4ea675c2a`, caught by `hm-blind-stats`)
- **Location:** `crates/stats-anova/src/posthoc/families.rs`, `crates/stats-survival/src/survival/sheet/km_sheet.rs`
- **What the user sees:** Executes `m = k - 1` treatment-vs-control comparisons, yet `SP8.6` footnote prints `"Family: all pairwise comparisons (m = k-1)"`.
- **Smallest case:** 4-group KW/Friedman/TrimmedMeans or 4-cohort KM with `MultiplicityMethod::Dunnett { control_column: 0 }` and `control_column: None`.

### F41: `FactorialAnova` 2-level simple effects (`k_t == 2`) with `Scheffe` executes `Sidak`, while prose & CLD caption claim `Scheffé`
- **Severity:** `P1` · **State:** fixed (`4ea675c2a` & `3775f6ae0`, caught independently by `hm-blind-ui` & `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_groups/factorial.rs`, `crates/stats/src/cld.rs`
- **What the user sees:** Engine replaces `Scheffe` with `Sidak` on 2-level simple effects (`"Sidak Adjusted P"`), while methods prose and CLD caption still claim `"Scheffé's test"`.
- **Smallest case:** 2×3 `FactorialAnova` with `MultiplicityMethod::Scheffe` simple effects.

### F42: Dunnett contrast fallback to Studentized Maximum Modulus (SMM) still labeled `"Dunnett"` in header, footnote, and prose
- **Severity:** `P1` · **State:** fixed (`4ea675c2a`, `3775f6ae0` & `c5750dc86`, caught by `hm-blind-stats`)
- **Location:** `crates/stats-anova/src/posthoc/{families.rs,factorial_families.rs}`, `crates/stats-core/src/multiplicity_tab.rs`, `crates/methods-report/src/describe_groups/{anova.rs,factorial.rs}`
- **What the user sees:** When contrast correlations cannot factor as rank-1 Dunnett loadings and fall back to conservative SMM, header/footnote/prose still report Dunnett without disclosing the SMM fallback.
- **Smallest case:** 4-condition non-sphericity RM ANOVA (`geisser_greenhouse = true`, `Dunnett`) whose contrast correlation matrix triggers SMM fallback.

### F43: `FactorialAnova` MV classical 3-way RM overrides `max_interaction_order < 3`, while prose claims reduced order
- **Severity:** `P1` · **State:** fixed (`3775f6ae0`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_groups/factorial.rs`
- **What the user sees:** Execution fits the full 3-way model (including 3-way interaction) with a Warn override, yet methods prose claims `"up to order-{max_interaction_order} interactions"`.
- **Smallest case:** MV 3-factor table, `three_way = true`, `three_way_rm_factors = Some([true, false, false])`, `max_interaction_order = 1` or `2`.

### F44: `CompetingRisks` on `SurvivalTable` prints default `0`/`1` codes instead of custom table codes and omits competing-event Gray's test
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** Reports `0`/`1` when `SurvivalTable` uses custom `censored_code`/`event_code`, and mentions only primary-event CIFs despite `cr-gray-test` reporting both primary and competing-event Gray's tests.
- **Smallest case:** `SurvivalTable` with `censored_code = 1, event_code = 2` and `CompetingRisksSpec::default()`.

### F45: `KaplanMeier` looks up nonexistent `"survival-summary"` tab ID and misstates multi-status MV skipped pairwise reason
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** Checks `"survival-summary"` instead of `"km-summary"` and prints `"Fewer than three active cohorts were analyzed"` on multi-status MV tables where pairwise log-rank tests were skipped because endpoints are paired on the same subjects / `< 3` groups per endpoint.
- **Smallest case:** MV table with `mv_status_columns = [1, 2, 3]`, `mv_group_column = None`, `multiplicity = Bonferroni`.

### F46: Pre-summarized `OneSampleT` with empty `selected_data_sets` runs Column 1 only while prose/accounting lists all columns (plus `Dirty` raw multi-col family size)
- **Severity:** `P1` · **State:** fixed (`3775f6ae0`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/{lib.rs,accounting.rs,describe_groups/two_group.rs}`
- **What the user sees:** Lists all 3 columns as analyzed when `OneSampleT` on pre-summarized `MeanSdN` with `selected_data_sets = []` executed only Column 1; on `Dirty` raw multi-col sheets with `selected_data_sets = []`, computes `family_size = 1` and drops multiplicity prose.
- **Smallest case:** 3-col `MeanSdN` table with `OneSampleT` and `selected_data_sets = []`.

### F47: Multi-column `OneSampleWilcoxon` mixed exact/asymptotic reports all asymptotic; `OneSampleT`/`OneSampleRatioT` TOST/JZS BF omits Column-1 scope
- **Severity:** `P1` · **State:** fixed (`4ea675c2a` & `3775f6ae0`, caught independently by `hm-reviewer` & `hm-blind-stats`)
- **Location:** `crates/stats/src/two_group/sheet/one_sample.rs`, `crates/methods-report/src/describe_groups/two_group.rs`
- **What the user sees:** Mixed exact+asymptotic multi-column `OneSampleWilcoxon` sets `AsymptoticNormal` instead of `MixedExactAndAsymptotic`, and multi-column `OneSampleT`/`OneSampleRatioT` omits that TOST/JZS BF ran on Column 1 only.
- **Smallest case:** 2-col `OneSampleWilcoxon` (col 1 `n = 8` untied, col 2 `n = 30`); 2-col `OneSampleT` with TOST/BF enabled.

### F48: `MultivariateSpec::Clustering` misstates consensus `k` criterion, skipped consensus (`n < 4`/`k_max < 2`), clamped `k_sweep_max`, and skipped/descriptive-only `kmeans-anova`
- **Severity:** `P1` · **State:** fixed (`63adc5c1c` & `5ca0e3e8d`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_models/multivariate.rs`
- **What the user sees:** Always claims max-silhouette selection even when consensus picked `k`, claims 17-index consensus/Gap ran when skipped, prints unclamped `k_sweep_max`, and claims cluster ANOVA tab ran when skipped (omitting descriptive-only / no P values disclosure).
- **Smallest case:** `Clustering { k_means_k: None, consensus_optimal_k: true, emit_anova_tab: true }` on `n = 12` or `n = 3`.

### F49: `MultivariateSpec::MultipleImputation` prints empty `"on ()"` predictors when auto-selected and falsely claims clamping on `Dirty` sheets
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe_models/multivariate.rs`
- **What the user sees:** With `response_column = Some(0)` and `predictor_columns = []`, engine regresses on all other columns while prose prints `"modeled <Y> on ()"`; on `Dirty` sheets with out-of-range `m`/`max_iters`, prose claims clamping when engine errors instead.
- **Smallest case:** 3-col table with `MultipleImputation { response_column: Some(0), predictor_columns: vec![] }`.

### F50: `DescriptiveStats` claims `"Normal and lognormal Q-Q coordinate tables were emitted"` when only `"normal-qq"` exists
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-stats`)
- **Location:** `crates/methods-report/src/describe.rs`
- **What the user sees:** Triggers lognormal Q-Q claim whenever EITHER `normal-qq` OR `lognormal-qq` exists (even when `emit_qq_tabs = false` or values `<= 0` prevented `lognormal-qq`).
- **Smallest case:** `DescriptiveSpec { run_normality_battery: true, emit_qq_tabs: false }` or `emit_qq_tabs: true` with `<= 0` values.

### F51: Injected `"Null hypothesis and supporting assumptions"` checklist contradicts actual execution across 5 analyses
- **Severity:** `P1` · **State:** fixed (`4ea675c2a`, caught by `hm-blind-stats`)
- **Location:** `crates/doc/src/analysis/assumptions.rs`
- **What the user sees:** `BlandAltman` hardcodes `"95% limits of agreement"` at 90%/99%; `MultipleRowTTests` claims `"adjusted across the tested row family"` when unadjusted & omits `Lognormal`; `Contingency` claims Fisher's exact & two-way independence on Chi-square/MC fallbacks and `PartsOfWhole` GOF; `NonlinearRegression` claims least-squares on `RobustCauchy`/`PoissonDeviance`/plot-only; `Manova` cites `"Box's M"` which CurveBook does not compute.
- **Smallest case:** Any of those 5 configurations -> inspect `sheet.checklist`.

### F52: Additional statistical & methods-report siblings (Poisson GLM separation, Linear GLM `rss=0` nested F, constant-group Glass's delta, PCA/PCR checklist & centered/clamped PCs, run-blocked RM averaging/`LinearTrend`, `PValueStack` FDR lead, `FrozenStale` power-design)
- **Severity:** `P2` · **State:** fixed (`4ea675c2a`, `63adc5c1c` & `3775f6ae0`, caught by `hm-reviewer` & `hm-blind-stats`)
- **Location:** `crates/methods-report/src/{lib.rs,describe.rs,describe_models/{mod.rs,multivariate.rs},describe_groups/{anova.rs,two_group.rs}}`, `crates/stats-multivariate/src/multivariate/sheet/pca_pcr.rs`
- **What the user sees:** Omitted separation/nested-F disclosures on Poisson/Linear GLM, false Glass's delta on zero-SD group, Parallel Analysis checklist when seed is `None`, `"standardized data"` for covariance PCA extra matrix, unclamped PCR PCs, omitted run-blocked replicate averaging/`LinearTrend` contrasts, `"adjusted P values"` on unstarred `PValueStack` FDR, `FrozenStale` power-design unreadability. *(Verified no-change on MANOVA constant response — already fails with `ZeroVariance` — and `Xy`/`Survival` X/Time exclusion notes — `CellCoord` intentionally stores `has_reason: false`.)*
- **Smallest case:** Respective edge cases per `#109` #2.5–2.6 & `#111` #17,19,20.

### F53: `NonlinearRegression` `FitMethod::PoissonDeviance` makes 3 false claims (equal weighting, Student's *t* Wald CI, unweighted `RowMeansOnly`)
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-ui`)
- **Location:** `crates/methods-report/src/describe_regression/mod.rs`
- **What the user sees:** Claims `"Equal weighting"` (Poisson IRLS uses `1/mu_i`), `"Student's t critical value"` (uses normal `z` with fixed `phi = 1`), and `"unweighted row means"` (`RowMeansOnly` preserves `rep_n` weights).
- **Smallest case:** `NonlinearFitSpec { fit_method: PoissonDeviance, profile_likelihood_ci: false, replicate_mode: RowMeansOnly }`.

### F54: `NonlinearRegression` residual normality claims D'Agostino–Pearson ran when `3 <= n <= 5000` only runs Shapiro–Wilk
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-ui`)
- **Location:** `crates/methods-report/src/describe_regression/mod.rs`
- **What the user sees:** `inference.rs:584-592` uses `shapiro_wilk.or_else(dagostino_pearson)` (D'Agostino–Pearson only runs for `n > 5000`), yet prose unconditionally claims all four tests ran.
- **Smallest case:** Nonlinear fit with `normality_of_residuals: true` and `3 <= n <= 5000`.

### F55: `LinearRegression` falsely claims ANCOVA of slopes & intercepts on constrained fits and standard-addition CI when forced through origin
- **Severity:** `P1` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-ui`)
- **Location:** `crates/methods-report/src/describe_regression/curves.rs`
- **What the user sees:** Claims ANCOVA of slopes & intercepts on non-origin `fixed_point` (skipped) and `force_through_origin` (slopes only), and claims standard-addition concentration with Fieller CI when forced through `(0, 0)` (undefined/omitted).
- **Smallest case:** Multi-dataset `LinearRegressionSpec` with `fixed_point: Some((1.0, 2.0))` or `force_through_origin: true` + `standard_addition: true`.

### F56: Fit, Spline/LOWESS, Transform, and Monte Carlo methods omissions (`profile_likelihood_ci` Wald fallback, Spline/LOWESS clamped df/knots & range, `Simulate` `hooked_means`/outliers, `MonteCarlo` `FitFlagRules`, `Transform::Math` non-log X / raw CI no-op, `RowStatistics` pre-summarized)
- **Severity:** `P2` · **State:** fixed (`63adc5c1c`, caught by `hm-blind-ui`)
- **Location:** `crates/methods-report/src/describe_regression/{mod.rs,curves.rs}`, `crates/methods-report/src/describe.rs`
- **What the user sees:** Omitted Wald fallback when profile-likelihood CI is unavailable, requested rather than achieved/clamped spline `df`/`knots` and omitted `plot_x_min`/`plot_x_max`, `Simulate` printing `0 group(s)` for `hooked_means` and omitting outliers, `MonteCarlo` omitting `FitFlagRules` exclusion, `Transform::Math` saying `"prior to logarithmic transformation"` on non-log X, and `RowStatistics` claiming `"across active replicates"` on pre-summarized/column tables.
- **Smallest case:** Respective edge cases per `#110` #12, #13, #15.

### F57: Dispersion & nested graph captions fabricate undrawn whiskers/error bars and omit drawn `CategoricalSummary` & XY small-*n* X bars
- **Severity:** `P1` · **State:** fixed (`a0824e58e`, caught by `hm-blind-ui`)
- **Location:** `crates/chart-core/src/{scales/dispersion.rs,column_grouped/nested.rs,survival_cat/{survival.rs,mod.rs}}`
- **What the user sees:** Pre-summarized `BoxAndWhisker`/`Raincloud` claim `"Whiskers: Tukey 1.5×IQR"`; `GraphKind::Survival` fabricates SD/IQR/Range error bars, claims `"95% CI"` on CI-less Cox curves, and mislabels 90%/99% KM ribbons as `"95% CI"`; `FloatingBar`/`BeforeAfterLines` claim undrawn error bars; nested `GeometricMean` prints `"SD"`/`"SEM"` instead of `"geometric SD"`/`"geometric SEM"` and misattributes small-n 95% CI omission to drawn SD; `MultipleVariables` `CategoricalSummary` omits drawn error bars on `BoxAndWhisker`/`Violin`/`Raincloud`/`BeforeAfterLines`; XY `x_error_bars` small-`n` omissions are missing from captions/notices.
- **Smallest case:** Respective graph configurations per `#110` #4, #5, #6, #7, #14.

### F58: `methods-report` claims CLD when skipped on figure, and significance-bracket `SummaryStars` use stale `multiplicity.threshold` at 99% CI
- **Severity:** `P1` · **State:** fixed (`3775f6ae0` & `a0824e58e`, caught by `hm-blind-ui`)
- **Location:** `crates/methods-report/src/lib.rs`, `crates/chart-core/src/column_grouped/brackets_cld.rs`
- **What the user sees:** `methods-report` emits CLD prose even when CLD was skipped (`Dunnett`, `Stacked`, `Superimposed`, etc.); significance-bracket `SummaryStars` uses raw `threshold = 0.05` on 99% CI FWER tests (`alpha = 0.01`), drawing `**` on `p = 0.005` while the result sheet displays `*`.
- **Smallest case:** Linked `CompactLetterDisplayOnly` on `Stacked` or Dunnett ANOVA; 99% CI Tukey ANOVA with `SummaryStars` bracket at `p = 0.005`.

### F59: Stale/frozen/imported disclosures missing across 5 chart components + Volcano FWER/pre-transformed Y-axis + XY legend swatch + Gardner–Altman `99.9%` rounding
- **Severity:** `P1` · **State:** fixed (`a0824e58e`, caught by `hm-blind-ui`)
- **Location:** `crates/chart-core/src/{column_grouped/brackets_cld.rs,xy/{fit_overlay.rs,series.rs,legend_format.rs},equation_box/mod.rs,fit_summary.rs}`, `crates/chart/src/multivariate_layout/diagnostics/{volcano_ba.rs,estimation_plot/two_group.rs}`
- **What the user sees:** `Dirty`/`FrozenStale`/`ImportedStale` CLD/brackets, `FrozenStale` XY curves/equations/embedded tables render without visual stale disclosure; `fit_summary.rs` hides `"Did not converge"`/`"Ambiguous fit"` behind stale/imported label; Volcano plot labels FWER-adjusted ANOVA and `"-log10(q)"` columns as `"-log10(P)"`; XY legend shows solid line without `[Ambiguous]` tag on dashed ambiguous fits and draws band swatch on bandless curves; Gardner–Altman rounds `99.9%` -> `"100% CI"`.
- **Smallest case:** Respective chart configurations per `#110` #10, #11, #16, #17.

### F60: Round-2 regression (`F59`) — Volcano Y-axis mislabels `"Unadjusted P"` and `"-log10(unadjusted P)"` as `"-log10(adj. P)"`
- **Severity:** `P1` · **State:** fixed (`735777b03`, caught by `hm-reviewer-2`)
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/volcano_ba.rs`
- **What the user sees:** `"unadjusted".contains("adj")` returns `true`, mislabeling unadjusted P columns as `"-log10(adj. P)"`.
- **Smallest case:** Volcano plot on a `"-log10(unadjusted P)"` or `"Unadjusted P"` column.

### F61: Incomplete `F30` — healthy Logistic GLM with `ProfileLikelihood` + `RobustSandwich` still falsely claims separation & ridge safeguard
- **Severity:** `P1` · **State:** fixed (`cb72a0223`, caught by `hm-reviewer-2`)
- **Location:** `crates/methods-report/src/describe_models/multivariate.rs`
- **What the user sees:** `families.rs:116` emits `"without separation"` in `glm-logistic-params`, still tripping `tab_has_footnote_containing(..., "separation")`.
- **Smallest case:** Converged non-separated Logistic GLM with `ProfileLikelihood` + `RobustSandwich`.

### F62: `Raw P` significance star mismatch between `ResultSheet` and `FullReport` (`MultipleRowTTests` FWER & FDR post-hoc tables)
- **Severity:** `P1` · **State:** fixed (`a58759825`, caught independently by `hm-reviewer-2` & `hm-blind-round2`)
- **Location:** `crates/methods-report/src/results.rs` (`PStarContext`)
- **What the user sees:** On `MultipleRowTTests` FWER at 99% CI & `threshold = 0.05`, `ResultSheet` stars `Raw P` at `0.01` while `Adjusted P` & `FullReport` use `0.05`; on FDR post-hoc (`Q = 0.10`, 95% CI), `ResultSheet` stars `Raw P` at `Q = 0.10` while `FullReport` stars `Raw P` at `0.05`. Aligned `results.rs` directly with engine contracts (`contracts_and_guards.rs:458`, `anova_strata_and_lsmeans.rs:311`, `tests.rs:871`) with zero existing stats tests modified.
- **Smallest case:** `MultipleRowTTests` `HolmBonferroni` (`99%`, `threshold = 0.05`) or `OneWayAnova` `BH` (`95%`, `Q = 0.10`) with `raw_p` between cutoffs.

### F63: Dead/inverted `F56` nonlinear `profile_likelihood_ci` Wald fallback & false `DF = 0` on non-converged fits
- **Severity:** `P1` · **State:** fixed (`cb72a0223`, caught by `hm-reviewer-2`)
- **Location:** `crates/methods-report/src/describe_regression/mod.rs`
- **What the user sees:** Requiring BOTH `"Status: Ambiguous"` and `ReportAll` is dead code (since `ReportAll` clears `cov.ambiguous`), leaving default ambiguous fits claiming profile-likelihood CIs ran; non-converged fits with `DF > 0` and `rsd = NaN` match `"N/A (DF = 0)"` and falsely claim `DF = 0`.
- **Smallest case:** Default `profile_likelihood_ci: true` ambiguous fit, or non-converged fit with `DF > 0`.

### F64: Power Analysis `TwoProportions` (`CohensH` + continuity / `Standardized(h)` + pooled-unpooled), `OneWayAnova` `k = unspecified`, & `OneSided` Gelman–Carlin two-sided switch
- **Severity:** `P1` · **State:** fixed (`a4e79f409`, `6ae43d8e2` & `cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/stats-power/src/power/sheet.rs`, `crates/methods-report/src/describe.rs`, `crates/testkit/src/metamorphic/methods_honesty/effects_and_params.rs`
- **What the user sees:** Claims Yates/Fleiss continuity correction and/or pooled-unpooled variance when uncorrected arcsine Cohen's *h* executed; prints `k = unspecified groups` when `k = means.len()`; omits two-sided switch in `OneSided` Gelman–Carlin design analysis.
- **Smallest case:** `PowerAnalysisSpec` `TwoProportions` with `CohensH` + `continuity_correction: true` or `PooledNullUnpooledAlt` + `Standardized(0.4)`.

### F65: Fleiss' Kappa methods prose claims nonexistent `"category-wise conditional kappa estimates"`
- **Severity:** `P1` · **State:** fixed (`cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **What the user sees:** Fleiss' κ computes and emits only overall κ, yet methods prose claims category-wise conditional kappa estimates were computed.
- **Smallest case:** Any `ContingencySpec { method: FleissKappa }`.

### F66: Three-way `FactorialAnova` on `GroupedTable` with `three_way_rm_factors: Some([true, ...])` and `repeated_measures: None` reports between-subjects OLS
- **Severity:** `P1` · **State:** fixed (`a58759825`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/describe_groups/factorial.rs`
- **What the user sees:** Execution runs 3-way RM/REML (Type III, omitted partial η²), while methods prose returns `RmEstimator::None` and claims between-subjects OLS, Type I SS, and partial η² while contradicting itself with `"Explicit three-way repeated-measures topology flags were applied"`.
- **Smallest case:** 4-column `GroupedTable`, `three_way: true`, `repeated_measures: None`, `three_way_rm_factors: Some([true, false, false])`, `mixed_effects_reml: true`, `ss_type: TypeI`.

### F67: `FactorialAnova` `TwoFactorFamilies` claims `"two-factor marginal families"` while executing simple-effect slice families
- **Severity:** `P1` · **State:** fixed (`a58759825`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/describe_groups/factorial.rs`
- **What the user sees:** Execution evaluates simple-effect within-level contrasts pooled per varying factor (zero marginal-mean contrasts), yet prose says `"two-factor marginal families"`.
- **Smallest case:** 2-way or 3-way `FactorialAnova` with `comparison_family_mode: TwoFactorFamilies`.

### F68: `XyTable` off-by-one column naming & `MultipleVariables` non-numeric predictor filtering (GLM, PCR, Multiple Imputation, Passing–Bablok)
- **Severity:** `P1` · **State:** fixed (`a4e79f409` & `cb72a0223`, caught independently by `hm-reviewer-2` & `hm-blind-round2`)
- **Location:** `crates/methods-report/src/describe_models/multivariate.rs`, `crates/doc/src/result/scope.rs`
- **What the user sees:** GLM on `XyTable` prints `"response Y1 on predictors (Y1)"` instead of `"(X)"`; PCR and MI index `XyTable` off-by-1 (`0 = X, 1.. = Y`); MI on `MultipleVariablesTable` lists `Label`/categorical columns as predictors; Passing–Bablok `scope.rs` indexes `y_column` directly into `data_sets`.
- **Smallest case:** Run GLM / PCR / MI / Passing–Bablok on an `XyTable` with `>= 2` Y datasets, or MI on `MultipleVariablesTable` with a `Label` column.

### F69: Cumming Estimation Plot (`CliffsDelta`) on separated groups plots raw median difference on the `"Cliff's δ"` axis
- **Severity:** `P1` · **State:** fixed (`735777b03`, caught by `hm-blind-round2`)
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/multi_group.rs`
- **What the user sees:** When groups are completely separated (constant BCa replicates -> `Err`), fallback computes raw median difference (`0.3` instead of true Cliff's δ `+1.0`) and plots it onto the `"Cliff's δ"` axis!
- **Smallest case:** `EstimationPlot` with `effect_size = CliffsDelta` on `[1.0, 1.1, 1.2]` vs `[1.3, 1.4, 1.5]`.

### F70: Cross-lane oracle alignment for mixed `F41` (`Scheffe` + `Sidak`) and `F42` (Welch `Dunnett -> SMM`)
- **Severity:** `P2` · **State:** fixed (`a4e79f409` & `a58759825`, caught by `hm-reviewer-2`)
- **Location:** `crates/testkit/src/metamorphic/methods_honesty/multiplicity.rs`, `crates/methods-report/src/describe_groups/anova.rs`, `crates/engine/tests/core_suite/methods_report/honest_groups/step5_regressions.rs`
- **What the user sees:** Testkit oracle flags truthful mixed `Scheffe`+`Sidak` prose on 2×2/2×3 `Standard` Factorial ANOVA and lacks SMM fallback recognition on Welch Dunnett -> SMM.
- **Smallest case:** Run `check_methods_report_honesty` on `res-f41-2x2`/`2x3` and Welch `Dunnett -> SMM`.

### F71: Dead `lookup_scalar` NaN check in GLM nested guard (`F52`) & `Dirty` paired multi-status KM self-contradiction (`F45`)
- **Severity:** `P2` · **State:** fixed (`cb72a0223`, caught by `hm-reviewer-2`)
- **Location:** `crates/methods-report/src/describe_models/{multivariate.rs,mod.rs}`, `crates/engine/tests/core_suite/methods_report/honest_models/regression_glm.rs`
- **What the user sees:** `lookup_scalar` filters `.is_finite()`, making `!v.is_finite()` dead (leaving Linear GLM `rss = 0` guard vacuous); `Dirty` multi-status paired KM claims no inter-cohort testing then claims Bonferroni pairwise comparisons ran.
- **Smallest case:** Linear GLM with `full.rss == 0`; `Dirty` multi-status KM (`mv_group_column: None`, `multiplicity: Bonferroni`).

### F72: Volcano plot linked to non-`MultipleRowTTests` post-hoc result draws threshold line at hardcoded `p = 0.05` while coloring at result `α`/`Q`
- **Severity:** `P2` · **State:** fixed (`735777b03`, caught by `hm-blind-round2`)
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/{mod.rs,volcano_ba.rs}`
- **What the user sees:** At `Q = 0.10` or `99%` CI (`α = 0.01`), points below the `1.301` line are colored Up/Down or points above it are colored Below threshold.
- **Smallest case:** Volcano plot targeting `OneWayAnova` with `BH` `Q = 0.10` or `99%` CI.

### F73: Horizontal `EstimationPlot` linked to `YuenT`/`PairedYuenT`/`PairedSignTest`/`ShiftFunction` ignores linked estimator
- **Severity:** `P2` · **State:** fixed (`735777b03`, caught by `hm-blind-round2`)
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/{multi_group.rs,shared.rs,two_group.rs}`
- **What the user sees:** Draws arithmetic mean ± SD and `"Mean difference"` instead of the linked trimmed-mean or median-difference estimator.
- **Smallest case:** Horizontal `EstimationPlot` linked to `TwoGroupComparison { method: YuenT }` or `PairedSignTest`.

### F74: Multi-series / mixed-axis dispersion subtitle lists incompatible omitted metrics & XY X-only small-*n* clarification
- **Severity:** `P2` · **State:** fixed (`735777b03`, caught by `hm-reviewer-2` & `hm-blind-round2`)
- **Location:** `crates/chart-core/src/{scales/dispersion.rs,column_grouped/nested.rs}`
- **What the user sees:** Prints `"Error bars: SD, SEM"` when Series 1 `(Median, Sem)` emitted zero SEM bars, and appends generic small-`n` note when only X omitted 95% CI while Y drew all rows.
- **Smallest case:** 2-series Column graph (`Mean+SD` & `Median+SEM`), or XY with Y `95% CI` (`n >= 4`) and X `95% CI` (`n <= 3`).

### F75: Contingency `2×2` empty-margin reduction, nonexistent `"contingency-effects"` tab ID, and McNemar zero-margin omitted ratios
- **Severity:** `P2` · **State:** fixed (`a58759825` & `cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/{describe_models/mod.rs,accounting.rs}`
- **What the user sees:** 3×2 table with an empty row executes reduced 2×2 Yates/ratios while prose omits them; McNemar with zero row margin omits ratios/Phi while prose claims them.
- **Smallest case:** 3×2 contingency with empty row + Yates, or McNemar `[[0, 0], [5, 10]]`.

### F76: `FrequencyDistribution` footnote hides auto-binning fallback & methods claims skipped Gaussian overlay
- **Severity:** `P2` · **State:** fixed (`a4e79f409` & `cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/stats-categorical/src/frequency.rs`, `crates/methods-report/src/describe.rs`
- **What the user sees:** Footnote prints requested rule unchanged on FD -> Scott/Sturges/single-bin/fp-precision fallback; methods claims Gaussian curve overlaid when `n < 2` or `sd == 0`.
- **Smallest case:** `FrequencyDistribution` (`FreedmanDiaconis`, `overlay_gaussian: true`) on `[5, 5, 5, 5]`.

### F77: Sample-size / `"All columns analyzed"` over-reporting for subset-column analyses when `selected_data_sets: []`
- **Severity:** `P2` · **State:** fixed (`a4e79f409` & `a58759825`, caught by `hm-blind-round2`)
- **Location:** `crates/doc/src/result/scope.rs`, `crates/methods-report/src/accounting.rs`
- **What the user sees:** `TwoGroupComparison`, `RocCurve`, `MultipleRowTTests`, `BlandAltman`, and `PValueStack { column: Some(0) }` on 3+ column tables list unanalyzed columns as analyzed.
- **Smallest case:** 4-column `ColumnTable` with `TwoGroupComparison { method: UnpairedT }` and `selected_data_sets: []`.

### F78: Survival `KaplanMeier` self-contradiction when omnibus tests off + `CoxProportionalHazards` formula predictors `on ()` & unconverged/no-Schoenfeld
- **Severity:** `P2` · **State:** fixed (`a4e79f409` & `cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/describe_models/mod.rs`, `crates/doc/src/result/scope.rs`
- **What the user sees:** 3-cohort KM with omnibus tests disabled says `"without inter-cohort hypothesis testing"` before describing `survival-pairwise`; Cox PH with `formula` & `predictor_columns: []` prints `"across predictors ()"` and claims Wald/C-index/Schoenfeld even when omitted.
- **Smallest case:** 3-cohort KM with `log_rank_mantel_cox: false` + `Bonferroni`; Cox PH with `formula` & `predictor_columns: []` or `< 3` events.

### F79: Linear GLM `WeightingScheme::None` falsely claims WLS & `NonlinearRegression` `emit_cleaned_data_tab: true` without ROUT claims Cleaned Data tab
- **Severity:** `P2` · **State:** fixed (`cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/{describe_models/multivariate.rs,describe_regression/mod.rs}`
- **What the user sees:** `GlmWeightSpec::Scheme(WeightingScheme::None)` runs OLS yet claims WLS; `emit_cleaned_data_tab: true` with `outlier_handling: None` / `RobustCauchy` / `PoissonDeviance` claims Cleaned Data table was emitted.
- **Smallest case:** `GlmSpec { family: Linear, weights: Scheme(None) }`; `NonlinearFitSpec { outlier_handling: None, emit_cleaned_data_tab: true }`.

### F80: Six P3 wording/formatting polish mismatches (CMH `n_strata == 1` & fractional CI %, `PValueStack` BKY decision-value wording, Clustering non-Euclidean WCSS & column z-standardization, Cochran–Armitage `R × 2` + `Z`, CLD `TrimmedMeansAnova` subject, Run-blocked RM forced simultaneous CIs)
- **Severity:** `P3` · **State:** fixed (`a4e79f409`, `a58759825` & `cb72a0223`, caught by `hm-blind-round2`)
- **Location:** `crates/methods-report/src/{lib.rs,describe_models/{mod.rs,multivariate.rs},describe_groups/{anova.rs,correlation.rs}}`, `crates/stats-categorical/src/categorical/cmh.rs`, `crates/stats-survival/src/competing_risks.rs`, `crates/stats-multivariate/src/multivariate/sheet/mod.rs`, `crates/stats/src/cld.rs`
- **What the user sees:** Minor wording/rounding mismatches across the 6 edge cases in `#131` #18–#23.
- **Smallest case:** Respective configurations per `#131` #18–#23.

### F81: Round-3 regression (`F77`) — `MultipleRowTTests` on `ColumnTable` truncated to columns `0..2`, dropping Group B columns from accounting/scope (+ `scope.rs`/`accounting.rs` `XyTable` GLM/MR & `RocCurve` archetype parity)
- **Severity:** `P1` · **State:** fixed (`bfef3d766`, `020299417` & `ad3807b8f`, caught by `hm-reviewer-3` & `hm-reviewer-4`)
- **Location:** `crates/doc/src/result/scope.rs`, `crates/methods-report/src/accounting.rs`
- **What the user sees:** `MultipleRowTTests` on a 4-column `ColumnTable` splits all columns (`0..N/2` vs `N/2..N`), yet `F77` capped `ColumnTable` to `0..2`, omitting Group B from Study Context, Manuscript sample sizes, and excluded-cell accounting; `XyTable` GLM also listed unanalyzed Y columns in `scope.rs` and `accounting.rs`.
- **Smallest case:** 4-column `ColumnTable` (`A1, A2, B1, B2`) with `MultipleRowTTests` and `selected_data_sets: []`; 2-Y `XyTable` Linear GLM (`response_column: 0`).

### F82: Round-3 regression (`F78`) — separated / non-converged Cox PH with `>= 3` events falsely blames `"fewer than 3 events"` for omitted Schoenfeld tests (+ converged `< 3`-event Schoenfeld footnote false positive & NB2 `"null model"` guard)
- **Severity:** `P2` · **State:** fixed (`42f9266a1` & `a0681d945`, caught by `hm-reviewer-3` & `hm-reviewer-4`)
- **Location:** `crates/methods-report/src/describe_models/{mod.rs,multivariate.rs}`
- **What the user sees:** Non-converged/separated Cox PH with `>= 3` events omits Schoenfeld tests because covariance is non-estimable, yet prose blamed `"fewer than 3 events"`; conversely, bare `fl.contains("non-estimable")` matched `cox_sheet.rs:108`'s Schoenfeld footnote on converged `< 3`-event Cox fits (tightened to `"non-estimable se"`).
- **Smallest case:** Separated/non-converged Cox PH with 4 events (`cox-r2-sep-wald`); converged 2-event Cox PH (`cox-r4-2ev-conv`).

### F83: Incomplete `F63` — non-converged `NonlinearRegression` (`DF > 0`) falsely claims profile-likelihood or Wald CIs were computed (+ Volcano secondary `"unadjusted p"` header search)
- **Severity:** `P2` · **State:** fixed (`1597018cd` & `42f9266a1`, caught by `hm-reviewer-3`)
- **Location:** `crates/methods-report/src/describe_regression/mod.rs`, `crates/chart/src/multivariate_layout/diagnostics/volcano_ba.rs`
- **What the user sees:** Non-converged nonlinear fits (`HitMaxIters`/`Diverged`/etc.) with `DF > 0` omit parameter CIs (`CiBound::Unavailable`), yet prose claims profile-likelihood or Wald CIs were computed.
- **Smallest case:** Non-converged `NonlinearRegression` (`DF = 10`) with `profile_likelihood_ci: true` or `false`.

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class honest-methods
Started / deadline / ended: 2026-12-29T14:28:21+01:00 / 2026-12-29T21:28:21+01:00 / 2026-12-29T17:39:00+01:00
Result: Guarded all 33 AnalysisKind variants, all 5 ResultStatus variants, result-sheet headers/footnotes/checklists, and figure/CLD/nested/dispersion/diagnostic captions against honest-methods mismatches, proved 4/4 historical bugs caught with zero oracle adjustments, and fixed all 82 confirmed bugs found across Step 4 and four independent review/blind-search rounds in draft PR #743.
Guard: check_methods_report_honesty & check_result_sheet_label_honesty (crates/testkit/src/metamorphic/methods_honesty/*: 112 tests, 0.03s) + honest_groups (19 tests, 3.22s) + honest_models (20 tests, 1.11s) + metamorphic_coherence (8 tests, 0.55s) · >650 generated cases across all 33 AnalysisKind variants, 5 ResultStatus variants, PlainText/Markdown/LaTeX × Methods/FullReport, and chart captions · ~4.91s total run time
Proof on old code: 4 of 4 known bugs caught (CB-1855 on 2b4a344b1; CB-2030, CB-2034a/b, CB-2035 on bb86c83f5; 0 compiler edits on testkit oracle, 0 assertion changes) · missed: none
Found today: 82 confirmed (55 P1, 26 P2, 1 P3 bundle; plus 1 withdrawn oracle bug F25) · fixed 82 · left 0
Blind search: 3 strictly blind audits (hm-blind-stats: 22 verified bugs; hm-blind-ui: 18 verified bugs; hm-blind-round2 across 70+ files: 23 verified bugs) plus 4 independent diff-review rounds (hm-reviewer..hm-reviewer-4) uncovered F30-F83 (54 additional bugs + 7 guard/oracle loopholes); all 54 fixed, guarded, and re-verified green.
Checks: PASS — rebased onto green origin/main (f039324f5): clippy -D warnings (all 14 touched crates + --tests, 0 warnings), curvebook-testkit (112/112), curvebook-doc (246/246), curvebook-stats-core (40/40), curvebook-stats (325/325), curvebook-stats-anova (143/143), curvebook-stats-survival (52/52), curvebook-stats-categorical (46/46), curvebook-stats-power (29/29), curvebook-stats-multivariate (54/54), curvebook-fit (473/473), curvebook-chart-core (116/116), curvebook-chart (381/381), curvebook-methods-report (19/19), full curvebook-engine --test core_suite (699/699 passed, 0 failed in 27.96s, incl. honest_groups 19/19, honest_models 20/20, methods_report 98/98, metamorphic_coherence 8/8, advanced_stats_workflows 7/7), rustfmt --check (75 files, 0 diffs), xtask commands --check (153 commands) + layers/cleanroom/brands/secrets/telemetry/citations/version/screenshots/status (all PASS); NOT RUN LOCALLY: actionlint/shellcheck/cargo-deny (not installed locally; covered by GitHub CI) and docs-site (0 docs-site pages touched).
Pull request: https://github.com/HauserGroup/curvebook/pull/743 (ready for review, branch bugfix/run-2026-12-29-honest-methods)
Decisions for you: none
Not done: nothing
Next class: visible-target
```
