# 2026-12-29 · degenerate-data

**Now:** step 5 of 6, independent diff review and blind 20-minute rule-violation search · updated 22:12 CET · deadline 2026-12-30 04:44 CET
**So far:** guard proven (4 of 4 known bugs caught: `CB-2110`, `CB-2031`, `CB-2109`, `CB-2112`) · 25 findings verified (F1–F24 + F5b), 23 fixed (570+ guard violations eliminated), 3 deferred with strict xfails (F5b, F15, F22-GUM) pending maintainer calls on pinned tests
**Decisions for you:** 1. F15 separated logistic GLM ridge Wald CIs (`regression.rs:396-397, 1194-1227`); 2. F5b paired parametric `MultipleRowTTests` 1-ULP fixture (`statistical_analyses_and_validation.rs:581-610`); 3. F22-GUM `FirstOrderDeltaMethod` domain-boundary & one-sided `UpperLowerLimits` D1 GUM §5.1.2 oracles (`d1_normalization.rs:390-396, 539-575`); 4. Zero-variance struct/omnibus `(+Inf, 0.0)` & exact-fit zero-width CI tests pinned by existing unit/D1 tests (see full details under Decisions below)

## Log
- 20:44 Started (`degenerate-data`, 8-hour budget, deadline `2026-12-30 04:44 CET`). Open `bugfix/run-*` PR cap explicitly waived by maintainer (`#744`, `#745`, `#746`, `#747` open).
- 20:44 `origin/main` is `754bf30e5` (`#741`). Hosted CI on `main` is red on run `52578606205` (`CI / tests (4/4)` and `Workspace CI gate`); noted and left untouched per `GOAL.md`.
- 20:44 Created worktree `.cb-worktrees/run-2026-12-29-degenerate-data` on branch `bugfix/run-2026-12-29-degenerate-data` and committed run file. Dispatched 3 parallel read-only scouts.
- 20:53 Scouting complete: mapped all 4 known bugs, 33 analyses, 170 curve models, 8 transforms, and chart error bars. Started `guard-builder` (Step 2) and `prover` (Step 3 pre-build).
- 21:15 Step 2 complete: built `crates/engine/tests/core_suite/degenerate_data_guard/` (4 submodules, 9 tests, 0 clippy warnings, runs in 1.35 s). Uncarved run on HEAD (`754bf30e5`) reported 602 violations across 12 categories (F1–F24).
- 21:18 Step 3 complete: guard proven **4 of 4 known bugs caught** with zero compiler edits and zero warnings:
  - `bb86c83f5`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.32s` — caught **`CB-2110`** (235 `FALSE_SIGNIFICANCE`, 64 `FALSE_PERFECT_FIT`, 31 `ZERO_SE_INF_STAT_OR_ZERO_P` across ordinary/RM/REML/2-way/3-way ANOVA, ANCOVA, nested).
  - `c77d6cf1f`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.33s` — caught **`CB-2031`** (all 6 `logistic_glm`/`poisson_glm`/`negbin_glm` at `xfar ∈ {3e3, 1e4}` failed to converge), **`CB-2109`** (`MeanLowHigh` `FirstOrderDeltaMethod` `square_exact_0` collapsed to `0.0` and `reciprocal_pole` emitted finite error bars across `1/0`), and **`CB-2112`** (82 `FALSE_PERFECT_FIT` `R2 = 1` across linear, nonlinear, distant-X const-Y, and Lineweaver-Burk).
- 21:19 Removed detached proof worktrees and `/tmp` proof build dirs, committed guard + run log (`20e10f372`), pushed branch, and opened draft PR #748. Started Step 4 across 6 parallel disjoint crate fixers.
- 21:38 Decision raised (F15): suppressing finite ridge-damped Wald CIs on separated logistic GLM conflicts with pinned tests `crates/stats-regression/tests/core_suite/regression.rs:396-397` and `:1194-1227` (accidentally linearly separated). Kept both tests untouched and deferred F15 to strict xfail + Decisions for you.
- 21:49 Decision raised (F5b): rounding-dust guard in `paired_t_test_core` broke accidentally-constant fixture in `crates/engine/tests/core_suite/statistical_analyses_and_validation.rs:581-610` (`audit_7_paired_multiple_row_tests_return_bad_input`). Kept test untouched, deferred `paired_t_test_core` 1-ULP guard to strict xfail `F5b` + Decisions for you.
- 21:49–21:55 All 6 fixer lanes completed: `fixer-regression` (30/30 of F14/F16/F17 fixed; 57/57 tests), `fixer-xfer-chart` (F22 near-turning-point & UserExpr pole, F23 chart error bars, F24 transforms fixed; 716/716 tests), `fixer-fit` (68 -> 0 violations; 572/572 tests), `fixer-stats` (175 -> 0 violations; 375/375 tests), `fixer-multi-surv` (82 -> 0 violations; 161/161 tests), `fixer-anova` (287 -> 0 violations; 147/147 tests).
- 22:07–22:11 Wired strict `ExpectedFinding` tripwires (`F15`, `F22-GUM`, `F5b`), fixed non-overflow chart guard fixture (`[0.0, 1.5e308, 1.5e308]`), cleared 4 `xtask` hygiene hits (3 `allow(clippy::too_many_arguments)`, `ancova.rs` `xtask citations`), and verified ALL gates green: `fmt`, `layers` (45 pkgs), `citations` (0 violations, 156 modules / 911 routines), `brands`, `cleanroom`, `commands --check` (153), `schemas --check` (6), `secrets`, 14-crate `clippy --all-targets -D warnings` (0 warnings), `degenerate_data_guard` (9/9 in 1.08 s), `core_suite` (708/708), `engine --lib` (166/166), `chart`+`methods-report`+`mcp` (643/643), `ui-egui --lib` (643/643).
- 22:12 Committed Step 4 checkpoint and pushed to PR #748. Launching Step 5: fresh independent Diff Reviewer and fresh 20-minute Blind Rule-Violation Searcher.

## Findings

### F1: Linear line comparison reports P = 0 (significant slope/intercept difference) on constant non-dyadic Y
- **Severity:** P1 · **Location:** `crates/fit/src/linear.rs` (`compare_linear_lines_at_alpha`, `fit_with_intercept`, `fit_through_fixed_point`)
- **Smallest case:** 2-column XY table with constant `Y = 0.1` (`n = 3` per group) -> `Are slopes equal?` reports `P = 0.0`.
- **State:** fixed (guarded per-group and pooled `xs`/`ys` with `varies_only_by_rounding`; 3 -> 0 guard violations).

### F2: Poisson nonlinear regression reports PoissonPseudoR2 = 1.0 on constant non-dyadic Y
- **Severity:** P1 · **Location:** `crates/fit/src/solver/inference.rs` (`compute_poisson_gof`, `compute_weighted_gof_scaled`)
- **Smallest case:** XY table with constant `Y = 0.1` or `7.4`, `straight_line` with `PoissonDeviance` -> `PoissonPseudoR2 = 1.0`.
- **State:** fixed (`varies_only_by_rounding` guards across Poisson, weighted, and unweighted GOF; 2 -> 0 guard violations).

### F3: Nonlinear model comparison and residual diagnostics fabricate significance on constant-Y rounding dust
- **Severity:** P1 · **Location:** `crates/fit/src/{diagnostics.rs,solver/{comparison,inference}.rs}`
- **Smallest case:** Constant replicate `Y = 0.1` -> `lack_of_fit`, `homoscedasticity`, `runs_test`, or nested model F/LRT/AICc reports `P = 0` / significant.
- **State:** fixed (scale-relative dust guards across runs test, lack-of-fit, homoscedasticity, F/LRT/AICc, and removed `1e-300` clamp from `compute_information_criteria` & two-sided zero-SS comparisons; retained one-sided `compare_models_aicc` floor only where pinned by `comparison_and_ci.rs:132-210`).

### F4: Linear, Deming, and nonlinear fits emit zero-width CIs on constant/zero-residual Y, and nonlinear straight-line drops cells at 1e-160 scale
- **Severity:** P2 · **Location:** `crates/fit/src/{linear.rs,linear_deming.rs,diagnostics.rs,diagnostics_hougaard.rs,solver/{fit,datasets,curves,assembly,poly,lm}.rs}`, `crates/fit-models/src/library/{curves/{lines_poly,mod}.rs,pharma/dose_response.rs}`
- **Smallest case:** Constant `Y = 0.1` emits `[0, 0]` / `[0.1, 0.1]` CIs; scaling straight-line XY data by `1e-160` drops output cells to `Empty` under `UpToDate`.
- **State:** fixed (63 -> 0 guard violations: power-of-2 tiny-LS weight scaling, dimensionless Hougaard skewness, scale-relative initial guesses, constant-Y zero-width CI omission; non-constant exact-fit tests `comparison_and_ci.rs:1239-1255` and `d1_edge_matrix.rs:331-333` preserved untouched).

### F5: Two-group, one-sample, shift-function, and multiple-row t-tests report false significance on 1-ULP constant data
- **Severity:** P1 · **Location:** `crates/stats/src/{two_group/{parametric,nonparametric,yuen,shift_function,cliff,variance}.rs,column/wilcoxon.rs,lognormal.rs}`, `crates/stats-core/src/common.rs`
- **Smallest case:** `[0.3; 10]` vs `[0.1+0.2; 10]` or paired `[1.1..5.1]` vs `[1.0..5.0]` -> `P = 9.07e-21..0.008` and `Excludes Zero = true`.
- **State:** fixed everywhere except `paired_t_test_core` (`F5b` below); 44 -> 0 original guard violations.

### F5b: Paired parametric MultipleRowTTests fabricates significance on 1-ULP-constant paired differences
- **Severity:** P1 · **Location:** `crates/stats/src/two_group/parametric.rs` (`paired_t_test_core`)
- **Smallest case:** Paired parametric `multiple_row_t_tests` on `[0.3, 2.3, 3.3, 2.3, 3.3]` vs `[0.1+0.2, 2.1+0.2, 3.1+0.2, 2.1+0.2, 3.1+0.2]` (true diff `0.0`) -> `P = 0.00921, significant = true`.
- **State:** left (strict expected failure in `constant_response.rs`; existing test `crates/engine/tests/core_suite/statistical_analyses_and_validation.rs:581-610` accidentally relies on 1-ULP dust to avoid `EmptyInput` — awaiting maintainer call).

### F6: ROUT and Grubbs outlier detection fail on 1-ULP constant data (ROUT emits Text("∞"))
- **Severity:** P1 · **Location:** `crates/stats/src/column/outliers.rs`
- **Smallest case:** `[0.3; 5, 0.1+0.2]` -> ROUT emits `Text("∞")` in `Statistic`; Grubbs flags rounding dust.
- **State:** fixed (1 -> 0 guard violations).

### F7: Paired t-test silently drops cells at subnormal 5e-324 and two-sample KS runs on n = 1 per group
- **Severity:** P1 · **Location:** `crates/stats/src/two_group/{parametric,nonparametric}.rs`, `crates/stats/src/column/wilcoxon.rs`
- **Smallest case:** Paired t-test scaled to `5e-324` returns `UpToDate` with empty cells; `ks_two_sample` accepts `n_a = 1, n_b = 1`.
- **State:** fixed (exact power-of-2 diff scaling + `n >= 2` per group guard; 3 -> 0 guard violations).

### F8: Zero-SE post-hoc, descriptive, Bland-Altman, and two-group CIs emit SE = 0 with P = 0 or zero-width CIs [x, x]
- **Severity:** P2 · **Location:** `crates/stats-core/src/{multiplicity/posthoc.rs,multiplicity_tab.rs,primitives/summary.rs}`, `crates/stats/src/{column/{moments,sheet}.rs,two_group/{bland_altman,nonparametric,sheet/{populate,populate_nonparametric,bland_altman}}.rs}`
- **Smallest case:** Constant-distinct groups `[5,5,5]` vs `[6,6,6]` or constant paired diffs/columns emit `SE = 0, P = 0` and zero-width CIs `[x, x]`.
- **State:** fixed on `ResultSheet` and non-pinned structs (91 -> 0 guard violations; pinned struct/stat tests `multiplicity.rs:150-191`, `two_group_and_nonparametric.rs:2546-2550`, `shift_function.rs:285-296`, `d1_extended_stats_oracles.rs:483-491` preserved untouched and listed under Decisions).

### F9: Friedman test reports P = 0.00248 and Kendall's W = 1.0 on 1-ULP rounding dust
- **Severity:** P1 · **Location:** `crates/stats-anova/src/{nonparametric.rs,sheet/one_way/{mod,multiplicity}.rs}`
- **Smallest case:** Repeated-measures table with `[0.3; 6]` vs `[0.1+0.2; 6]` -> `P = 0.00248`, `Kendall's W = 1.0`.
- **State:** fixed (whole-table `varies_only_by_rounding` + shared `rank_with_ties`; 10 -> 0 guard violations).

### F10: REML mixed models fabricate finite log-likelihood and AIC/BIC from 1e-30 variance floor on constant responses
- **Severity:** P1 · **Location:** `crates/stats-anova/src/{reml/{mod,random_intercept,ar1,multi_vc}.rs,reml_unstructured.rs,sheet/{one_way/reml_emit.rs,factorial/reml.rs}}`
- **Smallest case:** Constant `Y = 0.1` under RM-REML (CS/AR1/Unstructured) or 2-way/3-way REML -> `REML LL = 100..1154`, `AIC = -1599..-155`.
- **State:** fixed (removed `1e-30` floor, emit `NaN`/blank with explanatory footnote, plus huge-offset Y centering; 99 -> 0 guard violations).

### F11: ANCOVA lacks Y-scaling (underflows at 1e-170 to SE = 0, P = 0 and collapses Group P to 1.0) and emits zero-width CIs on constant Y
- **Severity:** P1 · **Location:** `crates/stats-anova/src/ancova.rs`
- **Smallest case:** Scaling ANCOVA Y by `1e-170` collapses `Group P` from `4.26e-8` to `1.0` and emits `SE = 0, P = 0`; constant `Y = 0.1` emits zero-width CIs.
- **State:** fixed (exact `pow2_scale_exp`/`scale_pow2` Y-scaling, centering, zero-width CI & exact-noiseless slope SE omission, typed `DomainError` on SS/MS overflow; 22 -> 0 guard violations; pinned `constant_response.rs:124-127` preserved).

### F12: Extreme-scale overflow and subnormal underflow in One-Way and Factorial ANOVA (incl. RM and REML)
- **Severity:** P1 · **Location:** `crates/stats-anova/src/{effect_sizes,one_way,rm_two_way}.rs`, `crates/stats-anova/src/sheet/{one_way/{mod,multiplicity,rm,reml_emit},factorial/{mod,reml}}.rs`
- **Smallest case:** Ordinary one-way ANOVA at `1e-300`/`5e-324` underflows MSE to `0` (`SE = 0, P = 0`); RM/REML/Factorial ANOVA at `1e160`/`2^900` overflows and silently drops cells to `Empty`.
- **State:** fixed (exact power-of-2 scaling down to `2^-1074`, MSE underflow rescaling in multiplicity, typed `DomainError` on squared-unit SS/MS overflow; 26 -> 0 guard violations; pinned G-G `anova_core.rs:841` preserved with explicit overflow footnote).

### F13: ANOVA post-hoc families emit SE = 0, P = 0, and zero-width CIs on constant-distinct groups
- **Severity:** P2 · **Location:** `crates/stats-anova/src/{posthoc/families.rs,run_blocked.rs,sheet/{one_way/{multiplicity,tabs,rm},factorial/mod,nested}.rs}`
- **Smallest case:** Groups `[5,5,5]`, `[6,6,6]`, `[7,7,7]` under Tukey/Dunnett emit `SE = 0, P = 0` and zero-width CIs.
- **State:** fixed (130 -> 0 guard violations; pinned Bartlett and omnibus constant-distinct `(+Inf, 0.0)` tests preserved untouched and listed under Decisions).

### F14: Distant-X (xfar = 1e8, finite MLE exists) fails in logistic, simple_logistic, Poisson, and NegBin GLMs
- **Severity:** P1 · **Location:** `crates/stats-regression/src/{regression/{irls_linalg,logistic,poisson,negbin}.rs,glm_ext/mod.rs,simple_logistic/mod.rs}`
- **Smallest case:** Well-conditioned bulk + 1 non-separating point at `x = 1e8, y = 0` -> false rank deficiency / IRLS non-convergence / `Converged = 0`.
- **State:** fixed (robust median/Q75 centering, active-weight column-equilibrated thin-SVD IRLS, saturated-row-aware `EtaStepLimit`, removed `1e-12` weight/mu floors; 4 -> 0 guard violations).

### F15: Completely separated logistic GLM publishes finite Wald CIs via ridge-damped Phase 2 Hessian
- **Severity:** P1 · **Location:** `crates/stats-regression/src/regression/logistic.rs`
- **Smallest case:** Completely separated distant-X logistic data emits finite `OR CI [0.9979, 1.0031]`.
- **State:** left (strict expected failure in `distant_x_and_scales.rs`; conflicts with pinned `regression.rs:396-397` and accidentally-separated `regression.rs:1194-1227` — awaiting maintainer call).

### F16: Linear GLM fabricates finite AIC from 1e-300 floor on constant Y, and QuasiPoisson emits SE = 0, P = 0 on constant counts
- **Severity:** P1 · **Location:** `crates/stats-regression/src/regression/{linear,poisson,negbin,logistic,sheet/{mod,families}}.rs`
- **Smallest case:** Constant `Y = 0.1` in linear GLM emits `AIC = -5499..-583`; constant counts `[5; 5]` in QuasiPoisson emits `phi = 0, SE = 0, P = 0, CI = (5, 5)`.
- **State:** fixed (20 -> 0 guard violations; NIST StRD `Wampler1`/`Wampler2` certified `F = +Inf` preserved).

### F17: Passing-Bablok on constant Y emits zero-width CIs and declares proportional bias
- **Severity:** P2 · **Location:** `crates/stats-regression/src/regression/passing_bablok.rs`
- **Smallest case:** Varying X with constant `Y = 0.1` emits `slope CI = (0, 0)` and `"CI excludes 1 (proportional bias)"`.
- **State:** fixed (symmetric `varies_only_by_rounding` guard on X & Y returning `ZeroVariance`; 6 -> 0 guard violations).

### F18: Correlation, PCR, and MICE fabricate significance / perfect fit on 1-ULP dust, and all-excluded correlation does not fail cleanly
- **Severity:** P1 · **Location:** `crates/stats-multivariate/src/multivariate/{correlation,mice,pca,sheet/pca_pcr}.rs`, `crates/stats-core/src/primitives/correlation.rs`
- **Smallest case:** `[0.3; 5] ++ [0.1+0.2; 5]` yields `|r|, |rho|, |tau_b| = 0.745..1.0, P = 0..0.009`; PCR on 1-ULP outcome yields `P = 0.0667` + zero-width CIs; all-excluded correlation does not fail cleanly.
- **State:** fixed (42 -> 0 guard violations; preserves `max_pair_n == 1` for pinned chart heatmap test `diagnostics_and_distributions.rs:860-895`).

### F19: Extreme-scale overflow at 1e160 in MANOVA, unstandardized PCA, Clustering, and K-means feature ANOVA
- **Severity:** P1 · **Location:** `crates/stats-multivariate/src/{manova.rs,multivariate/{pca,clustering,kmeans_consensus,kmeans_anova,sheet/{mod,pca_pcr}}.rs}`
- **Smallest case:** Scaling data by `1e160` silently drops MANOVA / unstandardized PCA / K-means ANOVA cells to `Empty` under `UpToDate` (and overflows Euclidean squared distances).
- **State:** fixed (exact power-of-2 scaling + `"Exceeds f64 range"` overflow cell rendering with footnote/warning; 3 -> 0 guard violations).

### F20: ROC curve reports AUC = 1.0 and P = 1.08e-5 on 1-ULP constant data
- **Severity:** P1 · **Location:** `crates/stats-categorical/src/roc.rs` (plus `categorical/{kappa,sheet}.rs` zero-width Kappa CI omission)
- **Smallest case:** Controls `[0.3; 10]` vs Cases `[0.1+0.2; 10]` -> `AUC = 1.0, P = 1.08e-5`.
- **State:** fixed (3 -> 0 guard violations; pinned `CB-714` `roc_z_statistic` test `multivariate.rs:209-213` preserved untouched).

### F21: Kaplan-Meier RMST and Competing Risks emit zero-width CIs and P = 0 on all-censored or all-tied cohorts
- **Severity:** P1 · **Location:** `crates/stats-survival/src/{survival/{km,mod,cox,sheet/{mod,km_sheet,cox_sheet}}.rs,competing_risks.rs}`
- **Smallest case:** All-censored cohort emits `RMST SE = 0, CI = [tau, tau]`; all-tied groups emit `diff_se = 0, diff_p = 0.0`.
- **State:** fixed on `compare_rmst_groups`, Cox `1e±200` HR/CI guards, and all `ResultSheet` zero-SE CI cells (`CiBound::Unavailable` with footnotes; 34 -> 0 guard violations; pinned struct tests `survival.rs:978-980`, `competing_risks_tests.rs:34-36`, `competing_risks.rs:84` preserved untouched).

### F22: Math transform error propagation emits finite bars across domain boundaries / UserExpr poles and collapses near turning points
- **Severity:** P1 · **Location:** `crates/transform/src/ops/{math,math_presets}.rs`
- **Smallest case:** `Square` at `mean = 1e-16` collapses error bar to `2e-16`; `UserExpression("1/Y")` crossing `0` emits finite bar `2.0`; `FirstOrderDeltaMethod` on `ln`/`log10`/`log2`/`sqrt` with `mean - spread = -0.5 <= 0` and `UpperLowerLimits` `ReplicateEndpoints` retain finite/half bounds.
- **State:** partially fixed: near-turning-point `Square` (5 -> 0) and `UserExpression` pole/turning-point (1 -> 0) fixed; the remaining 29 `F22-GUM` domain-edge linearization and one-sided `UpperLowerLimits` cases are pinned by D1 GUM §5.1.2 oracle tests (`d1_normalization.rs:390-396, 539-575`, `math_tests.rs:117-120`) and left as strict expected failures awaiting maintainer decision.

### F23: Charts draw impossible error bars (N = 1 pre-summarized, center outside bounds, and silent overflow collapse)
- **Severity:** P1 · **Location:** `crates/doc/src/cell.rs`, `crates/chart-core/src/{xy/summary_stats.rs,column_grouped/mod.rs,scales/mapping.rs}`
- **Smallest case:** `MeanSdN`/`MeanSemN`/`MeanCvN` with `N = 1` draws SD/SEM error bars in SVG; `UpperLowerLimits`/`MedianIqr` with `center = 5` outside `[6, 10]` draws bars with 0 warnings; overflowing `GeometricMean` / `Mean±SD` drop/collapse whiskers with 0 warnings.
- **State:** fixed (16 -> 0 guard violations + log/logit/probit/reciprocal off-scale bound inversion guard).

### F24: Transform edge cases (subnormal RowStatistics geometric CI underflow, Normalize 1-ULP anchor explosion, CurveCalculus 2nd derivative on n = 2)
- **Severity:** P2 · **Location:** `crates/transform/src/ops/{row_stats,normalize_baseline}.rs`, `crates/transform-curve/src/{curve/{calculus,auc,mod},spline/{execute,types}}.rs`
- **Smallest case:** Subnormal `[1e-320, 1e-310]` `RowStatistics` underflows `Lower CI` to `0.0`; `Normalize` 1-ULP anchor span explodes to `-1.801e17`; `CurveCalculus` 2nd derivative on `n = 2` silently emits `0.0`.
- **State:** fixed (6 -> 0 guard violations + AUC phantom peak dust snap + spline `[-1e308, 1e308]` convex interpolation).

## Final report
