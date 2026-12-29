# 2026-12-29 · degenerate-data

**Now:** step 4 of 6, fixing F1–F24 across 6 parallel crate lanes · updated 21:19 CET · deadline 2026-12-30 04:44 CET
**So far:** guard proven (4 of 4 known bugs caught: `CB-2110`, `CB-2031`, `CB-2109`, `CB-2112`) · 24 findings verified (602 guard violations on HEAD), 0 fixed yet
**Decisions for you:** none (triaging zero-width CI tests during Step 4; any change touching pinned test expectations or statistical policy will be recorded here)

## Log
- 20:44 Started (`degenerate-data`, 8-hour budget, deadline `2026-12-30 04:44 CET`). Open `bugfix/run-*` PR cap explicitly waived by maintainer (`#744`, `#745`, `#746`, `#747` open).
- 20:44 `origin/main` is `754bf30e5` (`#741`). Hosted CI on `main` is red on run `52578606205` (`CI / tests (4/4)` and `Workspace CI gate`); noted and left untouched per `GOAL.md`.
- 20:44 Created worktree `.cb-worktrees/run-2026-12-29-degenerate-data` on branch `bugfix/run-2026-12-29-degenerate-data` and committed run file. Dispatched 3 parallel read-only scouts.
- 20:53 Scouting complete: mapped all 4 known bugs, 33 analyses, 170 curve models, 8 transforms, and chart error bars. Started `guard-builder` (Step 2) and `prover` (Step 3 pre-build).
- 21:15 Step 2 complete: built `crates/engine/tests/core_suite/degenerate_data_guard/` (4 submodules, 9 tests, 0 clippy warnings, runs in 1.35 s). Uncarved run on HEAD (`754bf30e5`) reported 602 violations across 12 categories (24 grouped findings F1–F24).
- 21:18 Step 3 complete: guard proven **4 of 4 known bugs caught** with zero compiler edits and zero warnings:
  - `bb86c83f5`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.32s` — caught **`CB-2110`** (235 `FALSE_SIGNIFICANCE`, 64 `FALSE_PERFECT_FIT`, 31 `ZERO_SE_INF_STAT_OR_ZERO_P` across ordinary/RM/REML/2-way/3-way ANOVA, ANCOVA, nested).
  - `c77d6cf1f`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.33s` — caught **`CB-2031`** (all 6 `logistic_glm`/`poisson_glm`/`negbin_glm` at `xfar ∈ {3e3, 1e4}` failed to converge), **`CB-2109`** (`MeanLowHigh` `FirstOrderDeltaMethod` `square_exact_0` collapsed to `0.0` and `reciprocal_pole` emitted finite error bars across `1/0`), and **`CB-2112`** (82 `FALSE_PERFECT_FIT` `R2 = 1` across linear, nonlinear, distant-X const-Y, and Lineweaver-Burk).
- 21:19 Removed detached proof worktrees and `/tmp` proof build dirs, committed guard + run log, pushed branch, and opened draft PR. Starting Step 4: fixing F1–F24 across 6 disjoint crate fixers.

## Findings

### F1: Linear line comparison reports P = 0 (significant slope/intercept difference) on constant non-dyadic Y
- **Severity:** P1 · **Location:** `crates/fit/src/linear.rs` (`compare_linear_lines_at_alpha`, `fit_with_intercept`)
- **Smallest case:** 2-column XY table with constant `Y = 0.1` (`n = 3` per group) -> `Are slopes equal?` reports `P = 0.0`.
- **State:** open (fixing)

### F2: Poisson nonlinear regression reports PoissonPseudoR2 = 1.0 on constant non-dyadic Y
- **Severity:** P1 · **Location:** `crates/fit/src/solver/inference.rs` (`compute_poisson_gof`, `compute_weighted_gof`)
- **Smallest case:** XY table with constant `Y = 0.1` or `7.4`, `straight_line` with `PoissonDeviance` -> `PoissonPseudoR2 = 1.0`.
- **State:** open (fixing)

### F3: Nonlinear model comparison and residual diagnostics fabricate significance on constant-Y rounding dust
- **Severity:** P1 · **Location:** `crates/fit/src/diagnostics.rs` (`compare_models_f_test`, `compare_models_lrt`, `compute_information_criteria`, `replicates_lack_of_fit_at_alpha`, `homoscedasticity_spearman_test`, `runs_test_at_alpha`)
- **Smallest case:** Constant replicate `Y = 0.1` -> `lack_of_fit`, `homoscedasticity`, `runs_test`, or nested model F/LRT/AICc reports `P = 0` / significant.
- **State:** open (fixing)

### F4: Linear, Deming, and nonlinear fits emit zero-width CIs on constant/zero-residual Y, and nonlinear straight-line drops cells at 1e-160 scale
- **Severity:** P2 · **Location:** `crates/fit/src/{linear.rs,linear_deming.rs,diagnostics.rs,solver/}`, `crates/fit-models/src/library/curves/lines_poly.rs`
- **Smallest case:** Constant `Y = 0.1` emits `[0, 0]` / `[0.1, 0.1]` CIs; scaling straight-line XY data by `1e-160` drops output cells to `Empty` under `UpToDate`.
- **State:** open (fixing)

### F5: Two-group, one-sample, shift-function, and multiple-row t-tests report false significance on 1-ULP constant data
- **Severity:** P1 · **Location:** `crates/stats/src/two_group/{parametric,nonparametric,yuen,shift_function,multiple_row}.rs`, `crates/stats/src/column/wilcoxon.rs`
- **Smallest case:** `[0.3; 10]` vs `[0.1+0.2; 10]` or paired `[1.1..5.1]` vs `[1.0..5.0]` -> `P = 9.07e-21..0.008` and `Excludes Zero = true`.
- **State:** open (fixing)

### F6: ROUT and Grubbs outlier detection fail on 1-ULP constant data (ROUT emits Text("∞"))
- **Severity:** P1 · **Location:** `crates/stats/src/column/outliers.rs`
- **Smallest case:** `[0.3; 5, 0.1+0.2]` -> ROUT emits `Text("∞")` in `Statistic`; Grubbs flags rounding dust.
- **State:** open (fixing)

### F7: Paired t-test silently drops cells at subnormal 5e-324 and two-sample KS runs on n = 1 per group
- **Severity:** P1 · **Location:** `crates/stats/src/two_group/{parametric,nonparametric}.rs`
- **Smallest case:** Paired t-test scaled to `5e-324` returns `UpToDate` with empty cells; `ks_two_sample` accepts `n_a = 1, n_b = 1`.
- **State:** open (fixing)

### F8: Zero-SE post-hoc and two-group CIs emit SE = 0 with P = 0 or zero-width CIs [x, x]
- **Severity:** P2 · **Location:** `crates/stats-core/src/multiplicity/posthoc.rs`, `crates/stats/src/two_group/`, `crates/stats/src/column/moments.rs`
- **Smallest case:** Constant-distinct groups `[5,5,5]` vs `[6,6,6]` or constant paired diffs emit `SE = 0, P = 0` and zero-width CIs `[x, x]`.
- **State:** open (fixing / triaging pinned tests)

### F9: Friedman test reports P = 0.00248 and Kendall's W = 1.0 on 1-ULP rounding dust
- **Severity:** P1 · **Location:** `crates/stats-anova/src/` (Friedman rank tie tolerance)
- **Smallest case:** Repeated-measures table with `[0.3; 6]` vs `[0.1+0.2; 6]` -> `P = 0.00248`, `Kendall's W = 1.0`.
- **State:** open (fixing)

### F10: REML mixed models fabricate finite log-likelihood and AIC/BIC from 1e-30 variance floor on constant responses
- **Severity:** P1 · **Location:** `crates/stats-anova/src/reml/{mod,random_intercept,ar1}.rs`, `reml_unstructured.rs`
- **Smallest case:** Constant `Y = 0.1` under RM-REML (CS/AR1/Unstructured) or 2-way/3-way REML -> `REML LL = 100..1154`, `AIC = -1599..-155`.
- **State:** open (fixing)

### F11: ANCOVA lacks Y-scaling (underflows at 1e-170 to SE = 0, P = 0 and collapses Group P to 1.0) and emits zero-width CIs on constant Y
- **Severity:** P1 · **Location:** `crates/stats-anova/src/ancova.rs`
- **Smallest case:** Scaling ANCOVA Y by `1e-170` collapses `Group P` from `4.26e-8` to `1.0` and emits `SE = 0, P = 0`; constant `Y = 0.1` emits zero-width CIs.
- **State:** open (fixing)

### F12: Extreme-scale overflow and subnormal underflow in One-Way and Factorial ANOVA (incl. RM and REML)
- **Severity:** P1 · **Location:** `crates/stats-anova/src/{one_way,factorial,rm_two_way,reml/mod}.rs`
- **Smallest case:** Ordinary one-way ANOVA at `1e-300`/`5e-324` underflows MSE to `0` (`SE = 0, P = 0`); RM/REML/Factorial ANOVA at `1e160`/`2^900` overflows and silently drops cells to `Empty`.
- **State:** open (fixing)

### F13: ANOVA post-hoc families emit SE = 0, P = 0, and zero-width CIs on constant-distinct groups
- **Severity:** P2 · **Location:** `crates/stats-anova/src/posthoc/families.rs`, `crates/stats-anova/src/{one_way,factorial}.rs`
- **Smallest case:** Groups `[5,5,5]`, `[6,6,6]`, `[7,7,7]` under Tukey/Dunnett emit `SE = 0, P = 0` and zero-width CIs.
- **State:** open (fixing / triaging pinned tests)

### F14: Distant-X (xfar = 1e8, finite MLE exists) fails in logistic, simple_logistic, Poisson, and NegBin GLMs
- **Severity:** P1 · **Location:** `crates/stats-regression/src/regression/{logistic,poisson,negbin,eta_step}.rs`, `crates/stats-regression/src/simple_logistic/mod.rs`
- **Smallest case:** Well-conditioned bulk + 1 non-separating point at `x = 1e8, y = 0` -> false rank deficiency / IRLS non-convergence / `Converged = 0`.
- **State:** open (fixing)

### F15: Completely separated logistic GLM publishes finite Wald CIs via ridge-damped Phase 2 Hessian
- **Severity:** P1 · **Location:** `crates/stats-regression/src/regression/logistic.rs`
- **Smallest case:** Completely separated distant-X logistic data emits finite `OR CI [0.9979, 1.0031]`.
- **State:** open (fixing)

### F16: Linear GLM fabricates finite AIC from 1e-300 floor on constant Y, and QuasiPoisson emits SE = 0, P = 0 on constant counts
- **Severity:** P1 · **Location:** `crates/stats-regression/src/regression/{linear,poisson,logistic}.rs`
- **Smallest case:** Constant `Y = 0.1` in linear GLM emits `AIC = -5499..-583`; constant counts `[5; 5]` in QuasiPoisson emits `phi = 0, SE = 0, P = 0, CI = (5, 5)`.
- **State:** open (fixing)

### F17: Passing-Bablok on constant Y emits zero-width CIs and declares proportional bias
- **Severity:** P2 · **Location:** `crates/stats-regression/src/regression/passing_bablok.rs`
- **Smallest case:** Varying X with constant `Y = 0.1` emits `slope CI = (0, 0)` and `"CI excludes 1 (proportional bias)"`.
- **State:** open (fixing)

### F18: Correlation, PCR, and MICE fabricate significance / perfect fit on 1-ULP dust, and all-excluded correlation does not fail cleanly
- **Severity:** P1 · **Location:** `crates/stats-multivariate/src/multivariate/{correlation,pcr,mice}.rs`, `crates/stats-core/src/primitives/correlation.rs`
- **Smallest case:** `[0.3; 5] ++ [0.1+0.2; 5]` yields `|r|, |rho|, |tau_b| = 0.745..1.0, P = 0..0.009`; PCR on 1-ULP outcome yields `P = 0.0667` + zero-width CIs; all-excluded correlation does not fail cleanly.
- **State:** open (fixing)

### F19: Extreme-scale overflow at 1e160 in MANOVA, unstandardized PCA, Clustering, and K-means feature ANOVA
- **Severity:** P1 · **Location:** `crates/stats-multivariate/src/{manova.rs,multivariate/{pca,clustering,kmeans_anova}.rs}`
- **Smallest case:** Scaling data by `1e160` silently drops MANOVA / unstandardized PCA / K-means ANOVA cells to `Empty` under `UpToDate` (and overflows Euclidean squared distances).
- **State:** open (fixing)

### F20: ROC curve reports AUC = 1.0 and P = 1.08e-5 on 1-ULP constant data
- **Severity:** P1 · **Location:** `crates/stats-categorical/src/roc.rs`
- **Smallest case:** Controls `[0.3; 10]` vs Cases `[0.1+0.2; 10]` -> `AUC = 1.0, P = 1.08e-5`.
- **State:** open (fixing)

### F21: Kaplan-Meier RMST and Competing Risks emit zero-width CIs and P = 0 on all-censored or all-tied cohorts
- **Severity:** P1 · **Location:** `crates/stats-survival/src/survival/{km,competing_risks}.rs`, `crates/stats-survival/src/sheet/km_sheet.rs`
- **Smallest case:** All-censored cohort emits `RMST SE = 0, CI = [tau, tau]`; all-tied groups emit `diff_se = 0, diff_p = 0.0`.
- **State:** open (fixing / triaging pinned tests)

### F22: Math transform error propagation emits finite bars across domain boundaries / UserExpr poles and collapses near turning points
- **Severity:** P1 · **Location:** `crates/transform/src/ops/math.rs`
- **Smallest case:** `FirstOrderDeltaMethod` on `ln`/`log10`/`log2`/`sqrt` with `mean - spread = -0.5 <= 0`, `UserExpression("1/Y")` crossing `0`, or `Square` at `mean = 1e-16` emits finite or `2e-16` error bars; `UpperLowerLimits` `ReplicateEndpoints` retains half-bound across domain boundary.
- **State:** open (fixing)

### F23: Charts draw impossible error bars (N = 1 pre-summarized, center outside bounds, and silent overflow collapse)
- **Severity:** P1 · **Location:** `crates/doc/src/cell.rs`, `crates/chart-core/src/{xy/summary_stats.rs,column_grouped/mod.rs,scales/mapping.rs}`
- **Smallest case:** `MeanSdN`/`MeanSemN`/`MeanCvN` with `N = 1` draws SD/SEM error bars in SVG; `UpperLowerLimits`/`MedianIqr` with `center = 5` outside `[6, 10]` draws bars with 0 warnings; `GeometricMean` (`[1e100, 1e300, 1e300]`) and `Mean±SD` (`[1e307, 1e308, 1e308]`) overflow/collapse with 0 warnings.
- **State:** open (fixing)

### F24: Transform edge cases (subnormal RowStatistics geometric CI underflow, Normalize 1-ULP anchor explosion, CurveCalculus 2nd derivative on n = 2)
- **Severity:** P2 · **Location:** `crates/transform/src/ops/{row_stats,normalize_baseline}.rs`, `crates/transform-curve/src/curve/calculus.rs`
- **Smallest case:** Subnormal `[1e-320, 1e-310]` `RowStatistics` underflows `Lower CI` to `0.0`; `Normalize` 1-ULP anchor span explodes to `-1.801e17`; `CurveCalculus` 2nd derivative on `n = 2` silently emits `0.0`.
- **State:** open (fixing)

## Final report
