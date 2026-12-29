# 2026-12-29 · degenerate-data

**Now:** step 5 (pass 2), auditing Pass-2 diff and running second blind search · updated 23:19 CET · deadline 2026-12-30 04:44 CET
**So far:** guard proven (4 of 4 known bugs caught: `CB-2110`, `CB-2031`, `CB-2109`, `CB-2112`) · 54 findings verified (F1–F53 + F5b), 51 fixed across Pass 1 + Pass 2, 3 left with strict xfails (F5b, F15, F22-GUM) pending maintainer calls · 4,502 tests pass, 0 failed, 0 clippy warnings
**Decisions for you:** 1. F15 separated logistic GLM ridge Wald CIs (`regression.rs:396-397, 1194-1227`); 2. F5b paired parametric `MultipleRowTTests` 1-ULP fixture (`statistical_analyses_and_validation.rs:581-610`); 3. F22-GUM `FirstOrderDeltaMethod` domain-boundary & one-sided `UpperLowerLimits` D1 GUM §5.1.2 oracles (`d1_normalization.rs:390-396, 539-575`); 4. `SummarizedPoint::reconstruct` spread overflow error variant (`cell.rs:970-975`, `analysis_and_format_invariants.rs:128-136`); 5. Pinned existing struct/omnibus `(+Inf, 0.0)` and exact-fit zero-width CI tests (details below)

## Log
- 20:44 Started (`degenerate-data`, 8-hour budget, deadline `2026-12-30 04:44 CET`). Open `bugfix/run-*` PR cap explicitly waived by maintainer (`#744`, `#745`, `#746`, `#747` open).
- 20:44 `origin/main` is `754bf30e5` (`#741`). Hosted CI on `main` is red on run `52578606205` (`CI / tests (4/4)` and `Workspace CI gate`); noted and left untouched per `GOAL.md`.
- 20:44 Created worktree `.cb-worktrees/run-2026-12-29-degenerate-data` on branch `bugfix/run-2026-12-29-degenerate-data` and committed run file. Dispatched 3 parallel read-only scouts.
- 20:53 Scouting complete: mapped all 4 known bugs, 33 analyses, 170 curve models, 8 transforms, and chart error bars. Started `guard-builder` (Step 2) and `prover` (Step 3 pre-build).
- 21:15 Step 2 complete: built `crates/engine/tests/core_suite/degenerate_data_guard/` (4 submodules, 9 tests, 0 clippy warnings, runs in 1.35 s). Uncarved run on HEAD (`754bf30e5`) reported 602 violations across 12 categories (F1–F24).
- 21:18 Step 3 complete: guard proven **4 of 4 known bugs caught** with zero compiler edits and zero warnings:
  - `bb86c83f5`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.32s` — caught **`CB-2110`**.
  - `c77d6cf1f`: `cargo test --locked -p curvebook-engine --test core_suite degenerate_data_guard -- --nocapture` -> `0 passed; 9 failed; finished in 1.33s` — caught **`CB-2031`**, **`CB-2109`**, and **`CB-2112`**.
- 21:19 Removed detached proof worktrees and `/tmp` proof build dirs, committed guard + run log (`20e10f372`), pushed branch, and opened draft PR #748. Started Step 4 across 6 parallel disjoint crate fixers.
- 21:38–22:12 Step 4 Pass 1 complete (`d18aa8b46`, 129 files): fixed 23 of 25 Pass-1 findings (F1–F24; deferred F5b, F15, F22-GUM as strict xfails); all 15/15 gates passed. Launched Step 5: 2 independent Diff Reviewers + 2 isolated 20-minute Blind Searchers.
- 22:26–22:38 Step 5 Pass 1 finished: Diff Reviewers found 10 blocking / 11 moderate issues in Pass-1 fixes (RM ANOVA zero-residual column-SD MSE guess, Hodges–Lehmann `1e17` outlier snap, `kmeans_anova` dust conjunction, GLM 1-ULP predictor amplification, `lack_of_fit` unscaling, `user_expr` pole/tiny-scale bypasses, `fit_is_zero_or_dust_ss` `1/Y^2` fallback, 3 silent no-op scale checks in guard), and Blind Searchers found 29 additional user-reachable violations (F25–F53). Dispatched 7-lane parallel Pass-2 closure wave.
- 22:51–22:58 All 7 Pass-2 closure lanes finished with zero existing test edits and zero clippy warnings.
- 23:18 `guard-builder` hardened existing guard assertions, added `pass2_gaps.rs` (1,231 LOC, 6 new tests covering all 45 F25–F53 & review items), and verified **14/14 gates PASS**: `fmt`, `layers` (45 pkgs), `citations` (0 violations, 156 modules / 912 routines), `brands`, `cleanroom`, `commands --check` (153), `schemas --check` (6), `secrets`, 18-crate `clippy --all-targets -D warnings` (0 warnings), `degenerate_data_guard` (**15/15 in 1.14 s**, strict xfails: F15 3 + F22-GUM 29 + F5b 10), `engine --lib` (166), `core_suite` (714), 17 core/stats/fit/transform/chart/mcp crates (2,979), `ui-egui --lib` (643) — **4,502 passed, 0 failed, 0 ignored**.
- 23:19 Committed Pass-2 closure wave and pushed to PR #748. Launching Pass-2 Diff Reviewer (auditing `d18aa8b46..HEAD`) and second Blind Rule-Violation Searcher to verify convergence.

## Findings

### Pass 1 Findings (F1–F24 + F5b)
- **F1 (P1 — fixed):** Linear line comparison `compare_linear_lines_at_alpha` reported `P = 0.0` on constant non-dyadic `Y` (`0.1`, `7.4`, `98.6`), and `fit_with_intercept` lacked `varies_only_by_rounding` on `X`.
- **F2 (P1 — fixed):** Nonlinear `PoissonDeviance` reported `PoissonPseudoR2 = 1.0` on constant non-dyadic `Y`.
- **F3 (P1 — fixed):** Nonlinear model comparison (`F`, `LRT`, `AICc`) and residual diagnostics (`lack_of_fit`, `homoscedasticity`, `runs_test`) fabricated significance on constant-Y rounding dust.
- **F4 (P2 — fixed):** Linear, Deming, and nonlinear fits emitted zero-width CIs on constant Y, and `nonlinear_straight_line` dropped cells at `1e-160`.
- **F5 (P1 — fixed):** Two-group, one-sample, shift-function, and nonparametric multiple-row t-tests reported false significance on 1-ULP constant data.
- **F5b (P1 — left, strict xfail):** Paired parametric `MultipleRowTTests` (`paired_t_test_core`) still fabricates significance on 1-ULP constant paired diffs; existing test `crates/engine/tests/core_suite/statistical_analyses_and_validation.rs:581-610` accidentally relies on 1-ULP dust in row 1 to avoid `EmptyInput`.
- **F6 (P1 — fixed):** `ROUT` emitted `Text("∞")` and `Grubbs` flagged 1-ULP constant rounding dust.
- **F7 (P1 — fixed):** `paired_t` dropped cells at subnormal `5e-324`; `ks_two_sample` accepted `n = 1` per group.
- **F8 (P2 — fixed on ResultSheet & non-pinned structs):** Zero-SE post-hoc, descriptive, Bland–Altman, and two-group CIs emitted zero-width `[x, x]`.
- **F9 (P1 — fixed):** Friedman test reported `P = 0.00248, Kendall's W = 1.0` on 1-ULP dust.
- **F10 (P1 — fixed):** REML mixed models fabricated finite `REML LL` and `AIC/BIC` from `1e-30` floor on constant responses.
- **F11 (P1 — fixed):** ANCOVA underflowed at `1e-170` (`SE = 0, P = 0`, `Group P` collapsed `4.26e-8 -> 1.0`) and emitted zero-width CIs on constant Y.
- **F12 (P1 — fixed):** Extreme-scale overflow (`1e160`/`2^900`) and subnormal underflow (`1e-300`/`5e-324`) in One-Way and Factorial ANOVA (incl. RM & REML).
- **F13 (P2 — fixed on ResultSheet):** ANOVA post-hoc families emitted `SE = 0, P = 0` and zero-width CIs on constant-distinct groups.
- **F14 (P1 — fixed):** Distant-X (`xfar = 1e8`, finite MLE exists) failed in logistic, `simple_logistic`, Poisson, and NegBin GLMs.
- **F15 (P1 — left, strict xfail):** Completely separated logistic GLM publishes finite ridge-damped Wald CIs; conflicts with pinned `crates/stats-regression/tests/core_suite/regression.rs:396-397` and accidentally-separated `:1194-1227`.
- **F16 (P1 — fixed):** Linear GLM fabricated finite `AIC` from `1e-300` floor on constant Y; `QuasiPoisson` emitted `phi = 0, SE = 0, P = 0, CI = (5, 5)` on constant counts.
- **F17 (P2 — fixed):** Passing–Bablok on constant Y emitted zero-width CIs and declared proportional bias.
- **F18 (P1 — fixed):** Correlation, PCR, and MICE fabricated significance / perfect fit on 1-ULP dust; all-excluded correlation failed to return `InsufficientData`.
- **F19 (P1 — fixed):** Extreme-scale overflow at `1e160` in MANOVA, unstandardized PCA, Clustering, and K-means feature ANOVA.
- **F20 (P1 — fixed):** ROC reported `AUC = 1.0, P = 1.08e-5` on 1-ULP constant data (and Kappa emitted zero-width `[1, 1]` CIs).
- **F21 (P1 — fixed on compare_rmst_groups, Cox, & ResultSheet):** KM RMST and Competing Risks emitted zero-width CIs and `diff_p = 0.0` on all-censored / all-tied cohorts.
- **F22 (P1 — partially fixed; F22-GUM left as strict xfail):** Fixed near-turning-point `Square` (`mean = 1e-16`) and `UserExpression` poles/even-order poles/tiny-scale/one-sided turning points; 29 D1 GUM §5.1.2 linearization / one-sided `UpperLowerLimits` cases pinned by `d1_normalization.rs:390-396, 539-575` left as strict xfails pending maintainer decision.
- **F23 (P1 — fixed):** Charts drew impossible error bars (`N = 1` pre-summarized, center outside bounds, silent overflow collapse, log-axis off-scale bound inversion).
- **F24 (P2 — fixed):** `RowStatistics` subnormal geometric CI underflow & constant zero-width CI, `Normalize` 1-ULP anchor explosion, `CurveCalculus` 2nd derivative on `n = 2`, `AUC` phantom dust peaks, `Spline` `[-1e308, 1e308]` overflow.

### Pass 2 Findings from Step 5 Blind Search & Diff Review (F25–F53, all fixed & guarded in `pass2_gaps.rs`)
- **F25 (P1 — fixed):** Linear OLS & `compare_linear_lines` underflowed `rss = 0` at `Y ~ 1e-162` (`R² = 1, P = 0`) and emitted `P = 0` elevation test on two constant lines `[5;4]` vs `[10;4]`; `fit_ols_core` bypassed fixed-point `y_const_at_y0`.
- **F26 (P1 — fixed):** Constant-Y linear fits emitted zero-width confidence/prediction bands `[5, 5]` and forward interpolation CIs.
- **F27 (P1 — fixed):** Nonlinear shared fits & parameter contrasts emitted zero SEs / zero-width CIs / `P = 0` on two constant datasets (`[5;4]` vs `[10;4]`) and noisy `Y ~ 1e-160` (plus `lack_of_fit` unscaling, `fit_is_zero_or_dust_ss` `1/Y^2`/`1e-165`/all-zero Y, multi-dataset `1e-165` GOF/RMSE, and `(SE, Corr)` derived CIs).
- **F28 (P1 — fixed):** Nonlinear model comparison emitted literal `"inf (DFn, DFd)"` into result tabs & methods reports and inverted `AICc` at `1e-162`.
- **F29 (P1 — fixed):** Centered polynomial (`polynomial_3`..6) at `X ~ 1e160` underflowed `inv_s^k` to `B3 = 0, SE = 0, CI = [0, 0]`.
- **F30 (P1/P2 — fixed):** `homoscedasticity_spearman_test` emitted `t = ±inf, P = 0` at `n = 3` (where exact minimum permutation `P = 1/3`).
- **F31 (P2 — fixed):** Deming regression at `Y ~ 1e-165` underflowed `s_yy` and `sy_x` to `0.0` (plus `fit-models` 7 dose-response 1-ULP snaps & `StraightLine` `±1e308` overflow).
- **F32 (P1 — fixed):** `levene_variance_core` / `levene_variance_test` fired `F = 9.0, P = 0.0077` on 1-ULP dust and `Levene: F = inf, p < 0.0001` warning on `n = 2` unpaired t-tests (plus Hodges–Lehmann `1e17` outlier snap, `summarize_pre_summarized_points` `0.7`, subnormal `unpaired_t`/`welch_t`, `linear_trend_test` 1-ULP).
- **F33 (P1 — fixed):** Bootstrap `Percentile` emitted exact zero-width `[c, c]` CIs and `BCa` emitted 1-ULP collapsed CIs on constant/1-ULP data.
- **F34 (P1 — fixed):** Normality battery (`Shapiro-Wilk`, `Anderson-Darling`, `D'Agostino-Pearson`, `Lilliefors KS`) & lognormal check fired `p < 0.0001` on 1-ULP constant `[0.3; 9, 0.1+0.2]`.
- **F35 (P1 — fixed):** Doksum Shift Function emitted `Excludes Zero = true` (`"9 / 9 deciles exclude zero"`) on constant groups even after omitting undefined CIs.
- **F36 (P1 — fixed):** Additive `O(1)` RM One-Way ANOVA reconstructed bogus residual MSE from between-subject SDs; per-group 1-ULP distinct groups bypassed Welch/post-hoc zero-variance guards; `run_blocked` & RM 2-way/3-way post-hoc underflowed at `1e-170`; RM non-sphericity constant-diff contrasts and `GamesHowell`/`TamhaneT2`/`DunnettT3` zero-SE pairs emitted `P = 0`.
- **F37 (P2 — fixed):** Factorial `clamp_ss_roundoff`, Nested `1e160` overflow, `ordinary_one_way_from_summary` `1e-200` underflow, and Welch/Brown–Forsythe `1e308` `grand_mean` overflow & `5e-324` `se_i` scaling.
- **F38 (P1 — fixed):** Multiple Logistic, Poisson, and NB2 GLMs amplified 1-ULP constant predictors into full-rank indicators with `P < 0.001`.
- **F39 (P1 — fixed):** `RobustSandwich` (HC1) linear GLM emitted `SE = 0.0` and false `"Exact linear fit"` at `1e-170` and `1e160`; OOS predictions underflowed to `SE = 0, [fit, fit]` at `1e-170` and exact fits.
- **F40 (P1 — fixed):** Multiple GLMs, `SimpleLogistic`, and Cox PH `ProfileLikelihood` emitted exact zero-width `[1.0, 1.0]` OR/RR/HR CIs at `x ~ 1e17` (and Cox/RMST replaced over-broad `1e-12`/`1e-300` CI floor with `values_equal_within_rounding`).
- **F41 (P1 — fixed):** Passing–Bablok emitted zero-width CIs/bands and false bias claims on exact linear data and pushed `NaN` slopes on `±1e308`.
- **F42 (P1 — fixed):** Survival log-rank, Gehan–Breslow, Gray's test, and Cox PH fabricated `P = 0.0027` on 1-ULP tied survival times (`0.3` vs `0.1+0.2`); `kmeans_anova` dust conjunction emitted `F = 3e32, P = 0, R² = 1` on constant clusters; Cohen/Fleiss Kappa two-pass centered variance.
- **F43 (P2 — fixed):** MICE `pool_imputed_means` / `pool_imputed_regression` underflowed to `Pooled SE = 0.0` at `1e-170`.
- **F44 (P2 — fixed):** PCR back-transformed SE underflowed to `0.0` at `X ~ 1e165` / `Y ~ 1e-165`.
- **F45 (P2 — fixed):** Cox PH under `Efron`/`Breslow` declared `converged = true` with finite HR CI on all-tied survival times (zero comparable pairs), and all-censored KM/CIF curve overlays emitted zero-width `[0,0]`/`[1,1]` bands.
- **F46 (P2 — fixed):** `PerSubject` AUC emitted zero-width Student-t CI `[15, 15]` on constant curves.
- **F47 (P2 — fixed):** `Math` `AsymmetricEndpoints` emitted zero-width transformed CI on `SD = 0`.
- **F48 (P2 — fixed):** `FitSplineLowess` inverse interpolation on constant `Y = 5` fabricated `X = x_0` + `"Multiple crossings (201)"` (and fixed duplicate `x_hi - x_lo` overflow in `solve_inverse_with_grid`).
- **F49 (P1 — fixed):** Linear auto-ranging inflated huge-offset `1e12 + {0, 1, 2}` by `0.1 * |base| = 1e11`, collapsing all error bars to zero pixels.
- **F50 (P2 — fixed):** Unclipped Violin / Raincloud synthesized a fake `±10%` density band on constant data with no warning (plus `prune.rs` `sd=1e-165`, `explicit_bounds` 1-ULP tolerance, log `!is_lower` clamping, `row_stats` footnote separation).
- **F51 (P1 — fixed):** Gardner–Altman Estimation Plot drew zero-height whiskers on constant groups and underflowed/overflowed `unpaired_diff_ci` at `1e-165` / `1e160`.
- **F52 (P2 — fixed):** `ParameterCorrelationHeatmap` hardcoded `r = 1.00` for 1-column `n = 1` or constant tables.
- **F53 (P2 — fixed):** Methods Report claimed Wald CIs were computed on constant-Y / ambiguous nonlinear fits even when all parameter CIs were `Unavailable` / `Unstable`.

## Final report
