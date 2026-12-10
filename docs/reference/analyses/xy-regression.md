# XY regression, curves & calibration

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Simple and Deming linear regression, nonlinear regression and custom equations, simple logistic regression, Passing–Bablok method comparison, splines and LOWESS, area under the curve, and curve calculus — matching the **XY & Regression** group in **Analyze › Analyze…**. See [Curve fitting reference](../fitting.md) for solver, weighting, and DSL details, and [Statistical analyses reference](../analyses.md) for shared settings.

---

## Simple and Deming linear regression {#analysis-linear-regression}

Simple linear regression fits the ordinary least-squares line $Y = \beta_0 + \beta_1 X$. With two or more datasets, it compares slopes and elevations by ANCOVA. When both *X* and *Y* carry measurement error, switch to Deming (Model II) regression. The analysis works with XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `linear-regression`](../registry/tables.html#analysis-kind-linear-regression)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `fit.run` with `linear` (the preferred name), `simple_linear`, `linear_regression`, `deming`, or `deming_regression`.
- **Options and defaults:**
  - `deming_model_ii`: boolean (default `false`). `deming_error` sets the Model II error-variance model: `EqualError` (orthogonal regression, $\lambda = \sigma_x^2 / \sigma_y^2 = 1.0$), `{"StandardDeviations": {"sd_x": ..., "sd_y": ...}}`, or `{"VarianceRatio": {"lambda": ...}}` ($\lambda = \sigma_x^2 / \sigma_y^2$). Deming SEs come from the leave-one-out jackknife.
  - `force_through_origin`: boolean (default `false`). When `true`, $\beta_0 = 0$ and $\text{df} = n - 1$. The more general `fixed_point` takes an optional `[x0, y0]` and constrains the line to $Y - y_0 = \beta_1 (X - x_0)$.
  - `standard_addition`: boolean (default `false`). When `true`, the analysis reports the unknown concentration $-\hat{X}_{\text{int}}$ with negated Fieller limits.
  - `extend_line_to_x_intercept`: boolean (default `false`). When `true`, the plotted regression line is extended to $Y = 0$.
  - `confidence_bands` and `prediction_bands`: booleans that add pointwise Student-*t* confidence and prediction bands to the curve (not simultaneous Working–Hotelling bands).
  - `interpolate_unknowns`: boolean that turns on forward prediction ($X$ to $Y$) and exact Fieller inverse calibration ($Y$ to $X$).
  - `x_range_filter`: an optional inclusive `[x_min, x_max]` filter on the predictor. Related plot settings are `plot_x_min`, `plot_x_max`, and `plot_segments` (default `100`, maximum `10,000`).
- **Reported outputs:**
  - **Summary:** slope and intercept with their SEs and `conf%` *t*-based CIs, $X$-intercept with its exact Fieller confidence set (no SE), $1/\text{slope}$ (point estimate only), $R^2$, Pearson $r$, $S_{y.x}$, $\text{RSS}$, $F$, *P*, a Wald–Wolfowitz runs test along $X$, and a lack-of-fit *F* test based on replicates.
  - **Model Comparison:** ANCOVA tests of equal slopes and of equal elevations across datasets (the equal-elevations test is always computed; when the equal-slopes $P$ value is small, a caveat notes that comparing elevations assumes parallel lines).
  - **Interpolated Unknowns:** `Interpolated X` and `Interpolated Y` predictions, and the curve bands.
- **Diagnostic checks:** The checklist notes the error-variance ratio ($\lambda$) assumed by Deming regression, nonlinearity detected by the runs test, the replicate lack-of-fit result, and points excluded by the range filter.
- **Edge cases and limits:**
  - The analysis fails with insufficient data when $n \le 2$, or when $n \le 1$ if the line is forced through the origin.
  - It rejects non-finite points and zero variance in $X$. Simple linear regression accepts pre-summarized `(Mean, SD/SEM, N)` inputs; Deming regression rejects pre-summarized inputs because it needs raw pairs.
  - When `slope == 0` or the Deming jackknife variance collapses, the $X$-intercept and $1/\text{slope}$ are omitted.
- **References and verification:**
  - References: Deming (1943); Linnet (1990); Fieller (1954); Zar (2010) ANCOVA.
  - Verified against: NIST StRD benchmarks and `R 4.6.1` (`stats::lm`) ([verification overview](../../evidence/overview.md)).

---

## Nonlinear regression and custom equations {#analysis-nonlinear-regression}

This analysis fits built-in models ([Parametric Equations Registry](../registry/equations.html)) or custom equations, which run in a sandbox. Custom equations can be algebraic, piecewise (`<A>`/`<B>`), implicit, or first-order ODEs. The fitting method can be trust-region Levenberg–Marquardt, IRLS on the Poisson deviance, robust Cauchy regression, or ROUT outlier elimination. The analysis supports shared parameters, parameters linked from other results, profile-likelihood CIs, model comparison, and interpolation of unknowns. It works with XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `nonlinear-regression`](../registry/tables.html#analysis-kind-nonlinear-regression) and the [Curve fitting reference](../fitting.md)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `fit.run` with `nonlinear` (the preferred name), `nonlinear_regression`, `curve_fit`, `fit`, `custom_equation`, or `custom_dsl`. Any built-in equation ID can also be passed directly as `kind` (for example `log_agonist_vs_response_4pl` or `michaelis_menten`).
- **Options and defaults:**
  - Model:
    - `equation_id` names a built-in model, a user equation saved with `fit.saveUserEquation` or `fit.cloneBuiltinEquation`, or `"plot_distribution"`. With `"plot_distribution"`, the `plot_distribution` option selects a theoretical probability distribution to plot.
    - Alternatively, `custom_dsl` supplies an equation with `[Equation]`, `[InitialValues]`, `[Constraints]`, and `[Transforms]` sections.
  - Objective and weights:
    - `method`: `least_squares` (default), `poisson_deviance`, `robust_cauchy`, or `rout_outlier_elimination`.
    - `outlier_handling` (`None`, `IdentifyAndCountOnly`, or `Eliminate`), `emit_cleaned_data_tab`, and `fdr_q_percent` (default `1.0`, limited to $(0, 50]$).
    - `weighting`: `none` (default), `relative_square`, `relative`, `general_power_y` (with `weighting_power`), `inverse_x`, `inverse_x2`, or `observed_sd`.
    - `weighting_source`: `ObservedY`, or `PredictedY`, which weights by the height of the fitted curve using IRLS.
  - Constraints and solver:
    - `parameter_rules` sets each parameter's `scope` (`local`, `shared_global`, `constant`, `hooked_constant`, `per_dataset_constant`, or `column_title_constant`) together with `initial_override`, `lower_bound`, and `upper_bound`.
    - Relational inequality constraints go in the `[Constraints]` section (for example `KFast > KSlow`).
    - `replicate_fit_mode`: `IndividualReplicates` or `RowMeansOnly`.
    - `convergence_strictness`: `Default`, `Quick`, `Medium`, or `Strict`.
    - `max_iters`: default `1000`, with a hard cap of `50,000`.
    - `mv_y_columns` fits several responses from a Multiple Variables table.
    - Range and plotting: `x_range_filter`, `y_range_filter`, `plot_function_only`, `plot_x_min`, and `plot_x_max`.
  - Uncertainty, output, and diagnostics:
    - `profile_likelihood_ci` (default `true`), `show_standard_errors`, `identify_unstable_parameters`, and `identifiability_mode` (`IdentifyUnstableParameters`, `IdentifyAmbiguousFits`, or `ReportAll`).
    - Quality alerts and summaries: `flag_r_squared_below`, `fit_flag_rules`, `summary_parameter`, `create_summary_graph`, and `output_significant_digits`.
    - Optional outputs and tests: `confidence_bands`, `prediction_bands`, `interpolate_unknowns`, `replicates_lack_of_fit_test`, `normality_of_residuals`, `homoscedasticity_test`, `emit_extra_gof` (default `false`), `emit_residuals_tab`, and `emit_covariance_tab`.
  - Model comparison: `comparison` (`extra_sum_of_squares_f`, `aicc`, or `likelihood_ratio_test`), `comparison_question` (`AlternativeEquation`, `ParameterInvarianceAcrossDatasets`, `SingleGlobalCurveVsSeparate`, or `ParameterEqualsTheoretical`), `comparison_method`, `prefer_well_defined_fit`, `alternative_equation_id`, and `shared_parameter_comparison`.
- **Reported outputs:**
  - **Parameters and CIs:** estimates, SEs, Venzon–Moolgavkar profile-likelihood or Wald CIs (including open bounds), the dependency $R^2_j$, Hougaard's $|g_1|$, and notes on each parameter. Derived quantities (`EC50`, `KB`, `t_half`, `Span`, and analytical inflection points) are reported with SEs and CIs propagated by monotone transformation or by the delta method.
  - **Summary:** $N$, $K_{\text{free}}$, df, unweighted $R^2$, `rss`, `weighted_ss`, and $S_{y.x}$ (or `RSDR`). Enabling `emit_extra_gof` (off by default) adds adjusted $R^2$, `RMSE`, and the Willett–Singer weighted goodness-of-fit rows to the table (`AdjR2`, `RMSE`, and `WeightedR2` remain available as linkable scalars). Under `poisson_deviance` it adds the Poisson negative log-likelihood, deviance, pseudo-$R^2$, and dispersion. It also reports $\text{AIC}_c$, $\text{BIC}$, the runs test (one-sided for too few runs, dropping zero residuals, exact for small samples and continuity-corrected normal for large samples), the replicate lack-of-fit test, residual normality tests, and the Spearman test of homoscedasticity.
  - Additional tabs: **Residuals**, **Covariance Matrix**, **Model Comparison**, **Interpolated Unknowns** (`Interpolated Mean X` and `Interpolated Replicates`, with `Extrapolated` flags), and **Diagnostics** (`fit_auc`; see [Uncertainty and diagnostics](../fitting.md#uncertainty-and-diagnostics)).
- **Diagnostic checks:** Under `robust_cauchy`, the parametric covariance, CIs, and bands are deliberately omitted. A fit is flagged as ambiguous or unstable when the Jacobian is rank-deficient, when a dependency exceeds `0.9999`, or when a profile-likelihood bound reaches a plateau. The checklist also warns when `Dependency > 0.99`, when $|g_1| > 1.0$, and when $R^2$ falls below the chosen threshold.
- **Edge cases and limits:** On [pre-summarized XY subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N), the fit uses the exact sufficient statistics. Custom equations have strict limits: `4,096` AST nodes and `50,000` ODE steps per point (see [Custom DSL and ODE caps](../fitting.md#custom-dsl-and-ode)).
- **References and verification:**
  - References: Bates & Watts (1988); Seber & Wild (1989); Motulsky & Christopoulos (2004); Venzon & Moolgavkar (1988); Motulsky & Brown (2006); Moré (1978); Hairer, Nørsett & Wanner (1993).
  - Verified against: NIST StRD Nonlinear Least Squares, `R 4.6.1` (`stats::nls`, `stats::lm`), and `mpmath 1.3.0` (80- and 120-digit references) ([verification overview](../../evidence/overview.md); see [Curve fitting verification](../fitting.md#oracle-verification)).

---

## Simple logistic regression {#analysis-simple-logistic-regression}

This analysis fits a binary logistic regression with one predictor, $\ln\!\left(\frac{P(Y=1 | X)}{1 - P(Y=1 | X)}\right) = \beta_0 + \beta_1 X$, to an XY table with a single $Y$ subcolumn and binary outcomes $Y_i \in \{0, 1\}$. See [Analysis Registry: `simple-logistic-regression`](../registry/tables.html#analysis-kind-simple-logistic-regression).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `simple_logistic` (the preferred name), `simple_logistic_regression`, `stats.simple_logistic`, or `xy_logistic`.
- **Options and defaults:**
  - `emit_row_classification`: boolean (default `true`). Adds a table of the observed $(X_i, Y_i)$ and the predicted $\hat{P}(X_i)$ with CIs. Rows that have an $X$ value but a blank $Y$ (`(X_new, blank Y)`) receive predictions automatically.
  - `confidence_bands`: boolean (default `true`). Adds two-sided confidence bands, back-transformed through the inverse logit, to the sigmoid curve.
  - `classification_cutoff`: a threshold in $(0, 1)$ (default `0.5`).
  - `plot_x_min`, `plot_x_max`, and `plot_segments` (default `100`, maximum `10,000`).
- **Reported outputs:**
  - **Parameters and CIs** (`parameter-estimates`): $\hat{\beta}_0$ and $\hat{\beta}_1$ each with an asymptotic SE, an asymmetric profile-likelihood CI, and a Wald $Z$ and *P* value; plus the odds ratios $e^{\hat{\beta}_0}$ and $e^{\hat{\beta}_1}$ and $X_{50} = -\hat{\beta}_0 / \hat{\beta}_1$ with their estimates and profile-likelihood CIs (SE and Wald cells are left blank for odds ratios and $X_{50}$).
  - **Summary** (`goodness-of-fit`): $N$; the numbers of events and non-events; the separation status; the deviances $D_0$ and $D_1$; the likelihood-ratio statistic $G^2 = D_0 - D_1 \sim \chi^2_1$; $\text{AIC}$, $\text{AIC}_c$, and $\text{BIC}$; the Tjur, Cox–Snell, Nagelkerke, and McFadden $R^2$; the ROC AUC with its DeLong SE and CI; and the classification accuracy, sensitivity, and specificity.
  - **Curve Coordinates** (`roc-curve`), the optional **Interpolated Unknowns** tab (`row-classification`), and the sigmoid curve overlay.
- **Diagnostic checks:** The analysis detects collinearity (constant $X$), complete separation, and quasi-complete separation and reports them explicitly instead of returning diverging estimates. It warns when the less frequent outcome has fewer than 10 events.
- **Edge cases and limits:** The analysis rejects non-binary $Y$, outcomes that are all 0 or all 1, non-finite inputs, $N < 3$, tables that are not XY, and XY tables with more than one subcolumn. Whenever $G^2 \le \chi^2_{1, 1-\alpha}$, the profile-likelihood bounds of $X_{50}$ are reported as open.
- **References and verification:**
  - References: Hosmer, Lemeshow & Sturdivant (2013); McCullagh & Nelder (1989); Tjur (2009); Albert & Anderson (1984); Heinze & Schemper (2002); Venzon & Moolgavkar (1988); DeLong, DeLong & Clarke-Pearson (1988).
  - Verified against: `R 4.6.1` (`stats::glm(..., family = binomial)` and `confint`) ([verification overview](../../evidence/overview.md)).

---

## Passing–Bablok regression {#analysis-passing-bablok}

This analysis fits the Passing & Bablok (1983) nonparametric errors-in-variables regression line $Y = \alpha + \beta X$. The fit is robust to outliers and allows for measurement error in both *X* and *Y*. It works with Column, XY, and Multiple Variables tables (see [Analysis Registry: `passing-bablok`](../registry/tables.html#analysis-kind-passing-bablok)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `passing_bablok` (the preferred name) or `stats.passing_bablok`.
- **Options and defaults:**
  - `x_column`: 0-based index of the reference assay *X* (default `0`).
  - `y_column`: 0-based index of the candidate assay *Y* (default `1`).
- **Reported outputs:**
  - **Summary** and **Parameters and CIs**: The slope $\hat{\beta}$ is the shifted median of the valid pairwise slopes $S_{ij} = (y_i - y_j)/(x_i - x_j) \ne -1$, using the offset $K = \text{count}(S_{ij} < -1)$, with Passing–Bablok rank-based CIs (clamped to extreme observed slopes for small samples). The intercept is $\hat{\alpha} = \text{median}(y_i - \hat{\beta}x_i)$, also with CIs.
  - Scalars: `Slope`, `Slope CI lower/upper`, `Intercept`, `Intercept CI lower/upper`, `CUSUM H`, `CUSUM statistic`, `CUSUM P value`, `N`, `Valid slopes`, and `K offset`.
  - **Residuals** (`pb-residuals`): `X`, `Y`, fitted values, and vertical residuals ($Y - \hat{\alpha} - \hat{\beta}X$).
- **Diagnostic checks:** The analysis runs the Passing & Bablok Kolmogorov-type CUSUM test for linearity ($H$, the statistic, and the *P* value). The checklist notes whether the confidence interval of the slope excludes 1 (proportional bias) and whether the confidence interval of the intercept excludes 0 (systematic bias).
- **Edge cases and limits:** At least $n \ge 3$ complete pairs are required. Exact duplicate points $(x_i, y_i) = (x_j, y_j)$ and slopes $S_{ij} = -1$ are dropped symmetrically. The analysis fails if no valid slopes remain or if only vertical ties remain. Pre-summarized XY subcolumns are rejected.
- **References and verification:**
  - References: Passing & Bablok (1983); Passing & Bablok (1984) (*J. Clin. Chem. Clin. Biochem.* 22(6):431–445); Dufey (2020) (*Int. J. Biostat.* 16(2):20190157).
  - Verified against: `SciPy 1.18.1`, using a different route from CurveBook's. The slope is the root of Kendall's τ between $X + Y$ and $Y - mX$ (Dufey 2020, Table 1), and the CUSUM statistic and *P* value come from a two-sample Kolmogorov–Smirnov test (`scipy.stats.ks_2samp`, `kstwobign`). The data include the NIST Dataplot examples, tied *X*, a slope of exactly $-1$, and duplicate points. The slope confidence interval's false-positive rate when $\beta = 1$ is checked by simulation against Passing & Bablok (1984), Table 1. No published rate exists for the intercept interval; the same simulation checks that it is not anti-conservative (it excludes 0 in about 3–5% of data sets when $\alpha = 0$). Rank-order regression values from `R 4.6.1` are also kept ([verification overview](../../evidence/overview.md)).

---

## Fit spline / LOWESS curve {#analysis-fit-spline-lowess}

This analysis draws a smooth curve through XY data without assuming a parametric equation. It can also produce a table of sampled `(X, Y)` coordinates and interpolate unknowns nonparametrically (`Y` from `X`, and `X` from `Y`). It works only with XY tables (see [Analysis Registry: `fit-spline-lowess`](../registry/tables.html#analysis-kind-fit-spline-lowess)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `fit_spline_lowess` (the preferred name), `spline_lowess`, `spline`, `cubic_spline`, `natural_cubic_spline`, `akima`, `akima_subspline`, `smoothing_spline`, `lowess`, `point_to_point`, or `fit.spline_lowess`.
- **Options and defaults:**
  - `method`: `natural_cubic_spline` (default), `akima_subspline`, `smoothing_spline`, `lowess`, or `point_to_point`.
  - `segment_count`: the number of polyline vertices, in `[2, 10000]` (default `200`). LOWESS automatically uses at least $4N$ vertices, capped at `10,000`.
  - `smoothing_knots` or `smoothing_df`: for Reinsch smoothing splines, either the number of knots ($\ge 2$) or the effective degrees of freedom ($\text{df} = \text{tr}(S_\lambda) \in [2, G]$).
  - `lowess_preset` (`coarse` = `0.75`, `medium` = `0.50` (the default), or `fine` = `0.25`), the optional `lowess_fraction` in `(0, 1]`, and `lowess_robustness_iters` (default `3`, maximum `20`).
  - `plot_x_min` and `plot_x_max`: optional explicit bounds for evaluating the curve.
  - `emit_curve_coordinates_tab`: boolean (default `false`). Adds a tab of the sampled `(X, Y)` vertices.
  - `interpolate_unknowns`: boolean (default `false`). Predicts $Y$ from $X$, and finds $X$ from $Y$ by solving $S(x) = y_{\text{unk}}$.
- **Reported outputs:**
  - **Summary** (`summary`): the method, the number of active points $N$, the number of distinct $X$ knots $G$, the vertex count, the domain bounds, RSS, and RMSE ($\sqrt{\text{RSS} / N}$ over all $N$ active points). For a smoothing spline it adds the effective $\text{df}$ and $\lambda$ (at the linear limit $\text{df} = 2$, the table shows `Infinity (linear limit)` and the `smoothing_lambda` scalar is omitted); for LOWESS, the span $f$ and the number of robustness passes. Scalars that other analyses can link to are `n_points`, `distinct_x`, `segments`, `rss`, `rmse`, `effective_df`, `smoothing_lambda`, and `lowess_span`.
  - **Curve Coordinates** (`curve-coordinates`, optional): the sampled `(X, Y)` vertices of the curve for each dataset.
  - **Interpolated Unknowns** (`interpolated-unknowns`, optional): forward predictions (out-of-domain $X$ values are left blank as `Out of domain` without extrapolating) and inverse predictions (when a non-monotonic curve crosses the target value more than once, the smallest $X$ root is placed in the value cell and all crossings are listed in Status).
- **Diagnostic checks:** The checklist warns when `lowess` runs on fewer than 20 active points and mentions the spline methods as alternatives for small samples.
- **Edge cases and limits:** For splines, Akima curves, and point-to-point curves, tied $X$ values are collapsed to `(x_g, mean y_g)`. For Reinsch smoothing splines, they are collapsed to means weighted by multiplicity. On pre-summarized XY tables, only the row means are used. The analysis rejects non-finite inputs, fewer than 2 distinct $X$ values, spans or df outside their valid ranges, and tables that are not XY.
- **References and verification:**
  - References: de Boor (1978); Akima (1970); Reinsch (1967); Hutchinson & de Hoog (1985); Cleveland (1979); Brent (1973).
  - Verified against: `R 4.6.1` (`stats::splinefun(..., method="natural")`, `stats::smooth.spline`, `stats::lowess`) and analytical benchmarks for Akima overshoot at a step ([verification overview](../../evidence/overview.md)).

---

## Area under the curve (AUC) {#analysis-area-under-curve}

This analysis computes the area under a curve by the linear trapezoidal rule (Yeh & Kwan 1978). It can restrict the area to a partial window `[x_min, x_max]`, interpolating at the window edges, and it can detect peaks above the baseline within that window. When the design allows, it reports Bailer (1988) standard errors for the signed net area. It works only with XY tables (see [Analysis Registry: `area-under-curve`](../registry/tables.html#analysis-kind-area-under-curve)).

The `X` values must be finite numbers in the units you want the area expressed in (see the [Numeric-X contract](../tables.md#numeric-x-contract)). For example, `X` values stored as day-fraction serial numbers give an AUC in days unless you convert them first, and `hh:mm:ss` text that was not parsed is ignored.

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `auc` (the preferred name), `area_under_curve`, or `transform.auc`.
- **Options and defaults:**
  - `baseline`: either `{ "mode": "fixed", "value": 0.0 }` (or a bare finite number; the default is $Y = 0$), or `{ "mode": "first_point" }` (or `"first_point"`), which uses $Y(\text{Start } X)$ within each series' clipped window.
  - `x_min` and `x_max`: optional inclusive bounds. When both are set, `x_min < x_max` is required. A bound that falls between data points is placed on the curve by linear interpolation, giving $(a, Y(a))$ and $(b, Y(b))$.
  - `independent_time_points`: boolean (default `false`). It must be `true` for the Bailer (1988) `NetAreaSe` to be computed.
  - `min_peak_height`: the non-negative height above the baseline that a peak must reach to be kept (default `0.0`).
  - `min_area_fraction`: the fraction of the positive area, in $[0.0, 1.0]$, that a peak must contain to be kept (default `0.0`).
- **Partial-window interpolation, Bailer knot weights, and peak clipping:**
  - When `x_min` and `x_max` are given, the data must cover them to within `tol(bound) = 1e-12 * max(1, |bound|)`. Floating-point jitter within this tolerance is snapped to the bound; a window that extends beyond the data fails.
  - Each segment $[x_i, x_{i+1}]$ is clipped to $[a, b]$; let $L = b - a$ be the clipped width. The analysis computes $t_a = (a - x_i) / (x_{i+1} - x_i)$, $t_b = (b - x_i) / (x_{i+1} - x_i)$, and the midpoint $m = (t_a + t_b) / 2$. The trapezoidal integral then accumulates the knot weights `w_i += L * (1 - m)` and `w_{i+1} += L * m`.
  - With the `first_point` baseline, the analysis subtracts $W = \text{End } X - \text{Start } X$ times the baseline's interpolation weights (`w_{k_0} -= W * (1 - t_0)`, `w_{k_0+1} -= W * t_0`). This makes $\sum_k w_k = 0$ and keeps the Bailer variance $\text{Var}(\text{Net Area}) = \sum_k w_k^2 \text{SE}_k^2$ exact even when the baseline shares knots with the integral.
  - `NetAreaSe` applies only to the signed `Net Area`. It is computed only when `independent_time_points` is `true` and every contributing knot has a finite SE (from $n \ge 2$ replicates or from parametric summary subcolumns). Otherwise `NetAreaSe` stays blank, and a diagnostic note either explains the independence assumption or names the knots with $n = 1$.
  - Peak detection runs on the clipped curve over `[Start X, End X]`, relative to the resolved baseline. Every peak therefore lies inside `[Start X, End X]`, and peaks are filtered by `min_peak_height` and `min_area_fraction`.
- **Reported outputs:**
  - **Summary** (`auc-summary`): Start X, End X, Span, N Points, Baseline, Positive Area, Negative Area, Net Area, Total Area, Net Area SE (Bailer, indep.), Peak Count, Peak X, Peak Y (for the tallest qualifying peak, breaking ties by largest area and then earliest $X$), and Status.
  - **Descriptive Summary** (`auc-peaks`, when any peak qualifies): Series, Peak #, Peak X, Peak Y, Height Above Baseline, Start X, End X, Area, and Area Fraction.
  - Scalars (keyed by dataset index): `PositiveArea`, `NegativeArea`, `NetArea`, `TotalArea`, and `NetAreaSe` (when computed).
  - Analyzable table: a Multiple Variables sheet (Series, Start X, End X, Span, N Points, Baseline, Positive Area, Negative Area, Net Area, Total Area, Net Area SE) that can feed further analyses or `table.importPlateMap` (`source.value_column`).
- **Diagnostic checks:**
  - When one or both window bounds are omitted, CurveBook compares the effective `Start X` and `End X` of all series and warns if the series cover different windows.
  - Missing or excluded interior rows between valid knots are bridged linearly (Yeh & Kwan 1978) and counted in an information note.
  - A series that cannot be computed (because its span is truncated or it has fewer than 2 distinct finite `X` values) keeps its row in the Series table, with blank numeric cells, an explanation in Status, and a warning. The analysis fails only if no series succeeds.
  - Text entries in `X` trigger a warning that explains the numeric-X requirement.
- **Edge cases and limits:** Tied `X` observations are collapsed to their arithmetic mean, pooling the summary moments or the replicate SEM. Validation fails for invalid bounds (`x_min >= x_max`), non-finite baselines, a negative `min_peak_height`, a `min_area_fraction` outside $[0, 1]$, and tables that are not XY.
- **References and verification:**
  - References: Yeh & Kwan (1978) (*J. Pharmacokinet. Biopharm.* 6(1):79–98); Bailer (1988) (*J. Pharmacokinet. Biopharm.* 16(3):303–309).
  - Verified against: `R 4.6.1`, `SciPy`, and exact closed-form benchmarks for partial windows and first-point knot weights ([verification overview](../../evidence/overview.md)).

---

## Curve calculus (differentiate, integrate, smooth) {#analysis-curve-calculus}

This analysis computes the numerical first or second derivative of a curve, its cumulative trapezoidal integral, or a smoothed version of it (Savitzky–Golay, moving average, or Cleveland LOWESS). It runs as a full XY analysis linked to its source data, and it publishes an `analyzable_data` table that further analyses can use. It works only with XY tables (see [Analysis Registry: `curve-calculus`](../registry/tables.html#analysis-kind-curve-calculus)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `curve_calculus` (the preferred name), `smooth_differentiate_integrate`, `differentiate`, `smooth`, or `transform.curve_calculus`.
- **Options and defaults:**
  - `operation` takes one of these values:
    - `first_derivative` or `second_derivative`, computed by shifted 3-point Lagrange quadratic differentiation on uniform or non-uniform grids.
    - `{"CumulativeIntegral": {"baseline": 0.0}}`.
    - `{"SmoothSavitzkyGolay": {"window": 5, "order": 2}}`.
    - `{"SmoothMovingAverage": {"window": 3}}`.
    - `{"SmoothLowess": {"span": 0.5, "robustness_iters": 3}}` (`robustness_iters` defaults to `3`, maximum `20`).
- **Reported outputs:**
  - **Summary** (`curve-calculus-summary`): `Operation`, `N Points`, `Start X`, `End X`, `Min Y`, `Max Y`, and `End Y`, plus linkable scalars `PointCount`, `MinY`, `MaxY`, and `EndY`.
  - **Curve Values** (`curve-calculus-values`, preview capped at the first `10,000` rows) and an **Analyzable Data** XY sheet holding the full differentiated, integrated, or smoothed curves. You can graph the sheet directly or pass it on to a regression or an AUC analysis.
- **Diagnostic checks:** Replicate and pre-summarized rows are collapsed to row means before computing the operation. Numerical differentiation rejects duplicate $X$ values, whereas cumulative integration starts at $(x_0, 0.0)$ and collapses tied $X$ values. The analysis also checks that a Savitzky–Golay window is odd and larger than the polynomial order ($w > \text{order}$), and that a LOWESS span lies in $(0, 1]$.
- **References and verification:**
  - References: Savitzky & Golay (1964); Gorry (1990); Cleveland (1979); Burden & Faires (2011) shifted Lagrange differentiation.
  - Verified against: `R 4.6.1` offline transform oracles ([verification overview](../../evidence/overview.md)).
