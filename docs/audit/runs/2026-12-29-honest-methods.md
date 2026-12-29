# 2026-12-29 · honest-methods

**Now:** step 5 of 6, all 28 confirmed Step 4 bugs fixed & 100% green (`b7669e0f7`) · running independent review (`hm-reviewer`) + 2 strictly blind searchers (`hm-blind-stats`, `hm-blind-ui`) · updated 15:22 · deadline 21:28
**So far:** Step 3 proof **4/4** · Step 4 **28/28 confirmed bugs fixed** (`honest_groups` 12/12, `honest_models` 11/11, `methods_report` 82/82, `metamorphic_coherence` 8/8, `testkit` 111/111, `methods-report` 19/19, `stats` 325/325, `fit` 473/473, `clippy -D warnings` 0 warnings) · draft PR `#743` updated · Step 5 launching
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

## Final report
