# XY regression, curves & calibration

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Simple and Deming linear regression, nonlinear regression and custom equations, simple logistic regression, Passing–Bablok method comparison, splines and LOWESS, area under the curve, and curve calculus — matching the **XY & Regression** group in **Analyze › Analyze…**. See [Curve fitting reference](../fitting.md) for solver, weighting, and DSL details, and [Statistical analyses reference](../analyses.md) for shared settings.

---

## Simple and Deming linear regression {#analysis-linear-regression}

### Overview & when to use

Use simple linear regression to fit the ordinary least-squares line $Y = \beta_0 + \beta_1 X$, compare slopes and elevations across multiple datasets by ANCOVA, or calibrate unknowns. When both *X* and *Y* carry measurement error, use Deming (Model II) regression instead. Open this analysis from **Analyze › Analyze…** under **XY & Regression**. It works with **XY**, **Grouped**, and **Multiple Variables** tables.

Key modeling options include:

- **Deming (Model II) error model:** Choose equal error variances (orthogonal regression, $\lambda = \sigma_x^2 / \sigma_y^2 = 1.0$), explicit measurement-error standard deviations for *X* and *Y*, or a known variance ratio $\lambda$. Deming standard errors are computed by leave-one-out jackknife.
- **Line constraints & standard addition:** Force the line through the origin ($\beta_0 = 0, \text{df} = n - 1$) or any fixed point $(x_0, y_0)$. Enable standard addition to report the unknown concentration $−\hat{X}_{\text{int}}$ with negated Fieller limits, or extend the plotted line to $Y = 0$.
- **Bands & interpolation:** Add pointwise Student-*t* confidence and prediction bands (not simultaneous Working–Hotelling bands), enable forward prediction ($X \to Y$) and exact Fieller inverse calibration ($Y \to X$), or filter the fit to an inclusive $X$ range.

### Reported outputs & interpretation

- **Summary:** Slope and intercept with SEs and *t*-based CIs, $X$-intercept with its exact Fieller confidence set (no SE), $1/\text{slope}$ (point estimate only), $R^2$, Pearson $r$, $S_{y.x}$, $\text{RSS}$, *F*, *P*, a Wald–Wolfowitz runs test along $X$, and a replicate lack-of-fit *F* test.
- **Model Comparison:** ANCOVA tests of equal slopes and equal elevations across datasets. The equal-elevations test is always computed; when the equal-slopes *P* value is small, a caveat notes that comparing elevations assumes parallel lines.
- **Interpolated Unknowns:** Forward `Interpolated Y` and inverse `Interpolated X` predictions, plus curve band coordinates.

See [Analysis Registry: `linear-regression`](../registry/tables.html#analysis-kind-linear-regression) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Notes the Deming error-variance ratio $\lambda$, nonlinearity detected by the runs test, replicate lack-of-fit results, and points excluded by an $X$-range filter.
- **Sample-size and input limits:** Fails when $n \le 2$ ($n \le 1$ when forced through the origin), when $X$ has zero variance, or when inputs are non-finite. Simple linear regression accepts pre-summarized `(Mean, SD/SEM, N)` inputs; Deming regression requires raw pairs.
- **Zero slope:** When the estimated slope is 0 or the Deming jackknife variance collapses, $X$-intercept and $1/\text{slope}$ are omitted.

### Defaults {#linear-regression-defaults}

| Setting | Default |
|---|---|
| Model & intercept | Ordinary least squares (`deming_model_ii = false`), unconstrained intercept (`force_through_origin = false`, `fixed_point` unset) |
| Deming error model (when enabled) | Equal error variances (`lambda = 1.0`), `deming_error_from_duplicates = false` |
| Replicates | Individual replicates (`replicate_fit_mode = individual_replicates`) |
| Bands & interpolation | Pointwise 95% confidence bands on (`working_hotelling_bands = false`), prediction bands off, `interpolate_unknowns = false`, `plot_segments = 100` |

### References & verification

- **References:** Deming (1943); Linnet (1990); Fieller (1954); Zar (2010) ANCOVA.
- **Verification:** Verified against NIST StRD benchmarks and R (`stats::lm`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `fit.run` with `kind` set to `linear` (preferred), `simple_linear`, `linear_regression`, `deming`, or `deming_regression`.
- **Key options:** `deming_model_ii` (default `false`), `deming_error` (equal error, explicit SDs, or variance ratio $\lambda$), `force_through_origin` (default `false`), `fixed_point` (`[x0, y0]`), `standard_addition` (default `false`), `extend_line_to_x_intercept` (default `false`), `confidence_bands`, `prediction_bands`, `interpolate_unknowns`, `x_range_filter`, `plot_x_min`, `plot_x_max`, and `plot_segments` (default `100`, max `10,000`).
- **Full wire schema:** See [Analysis Registry: `linear-regression`](../registry/tables.html#analysis-kind-linear-regression) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Nonlinear regression and custom equations {#analysis-nonlinear-regression}

### Overview & when to use

Use nonlinear regression to fit built-in pharmacology, kinetics, growth, and dose-response models ([Parametric Equations Registry](../registry/equations.html)) or sandboxed custom equations (algebraic, piecewise `<A>`/`<B>`, implicit, or first-order ODEs). Open it from **Analyze › Analyze…** under **XY & Regression**. It works with **XY**, **Grouped**, and **Multiple Variables** tables. See [Curve fitting reference](../fitting.md) for solver, weighting, and equation-language details.

Key capabilities include:

- **Fitting objectives & outlier handling:** Ordinary least squares (trust-region Levenberg–Marquardt), Poisson-deviance IRLS, robust Cauchy regression, or ROUT outlier detection (flagging or eliminating *candidate* outliers at $Q = 1\%$, with an optional cleaned-data tab). Automation can set $Q \in (0, 50]\%$. ROUT assumes the model, weighting, and independence hold and still produces false flags in ~1–3% of clean Gaussian datasets at $Q = 1\%$; parametric inference after data-driven elimination is post-selection/exploratory and should be compared against the all-data fit. Model comparisons (`Extra-SS F`, $\text{AIC}_c$) must use identical active observations across both models.
- **Weighting & replicates:** Unweighted, $1/Y^2$, $1/Y$, $1/X^2$, or $1/\text{SD}^2$ weighting using observed $Y$ or predicted $Y$ via IRLS, plus general power $1/Y^k$ and $1/X$ through automation only. Avoid empirical $1/\text{SD}^2$ weighting when each $X$ has few replicates (prefer model-based $1/Y^2$ or $1/|Y|$). Fit individual replicates or row means.
- **Constraints & parameter sharing:** Local, shared-global, constant, hooked-constant (linked from another result), column-title constant, or (automation only) per-dataset constant parameters, plus lower/upper bounds and relational inequality constraints (such as `KFast > KSlow`).
- **Model comparison & interpolation:** Compare an alternative equation, test parameter invariance across datasets, compare a single global curve against separate curves, or test a parameter against a theoretical value using extra-sum-of-squares *F*, $\text{AIC}_c$, or likelihood-ratio tests. Interpolate unknowns from fitted curves with optional confidence and prediction bands.

### Reported outputs & interpretation

- **Parameters and CIs:** Parameter estimates (with positive lognormal dose–response and binding constants parameterised on the log scale—such as `logEC50`, `logIC50`, `logKd`, `logKi`—and back-transformed to asymmetric CIs), SEs, Venzon–Moolgavkar profile-likelihood (default) or Wald CIs (including open bounds), dependency $R^2_j$, Hougaard's skewness $|g_1|$, and derived quantities (`EC50`, `KB`, `t_half`, `Span`, and analytical inflection points) with SEs and CIs propagated by monotone transformation or the delta method. Derived `EC50`/`IC50` values are *relative* to the fitted asymptotes unless absolute response targets are specified, and in 5PL models the location parameter $c$ is not $\text{EC}_{50}$.
- **Summary:** $N$, $K_{\text{free}}$, df, unweighted $R^2$, residual sum of squares, weighted sum of squares, $S_{y.x}$ (or RSDR), $\text{AIC}_c$, BIC, runs test (one-sided for too few runs, dropping zero residuals), replicate lack-of-fit test, residual normality tests, and Spearman homoscedasticity test. Do not judge nonlinear fit quality by $R^2$ alone—pair $R^2$ with $S_{y.x}$, residual plots, runs test, and parameter correlations. Optional extra goodness-of-fit rows add adjusted $R^2$, RMSE, and Willett–Singer weighted $R^2$; Poisson-deviance fits add negative log-likelihood, deviance, pseudo-$R^2$, and dispersion.
- **Additional tabs:** **Residuals**, **Covariance Matrix**, **Model Comparison**, **Interpolated Unknowns** (with `Extrapolated` flags), and **Diagnostics** (see [Uncertainty and diagnostics](../fitting.md#uncertainty-and-diagnostics)).

See [Analysis Registry: `nonlinear-regression`](../registry/tables.html#analysis-kind-nonlinear-regression) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Identifiability & ambiguity:** A fit is flagged as ambiguous or unstable when the Jacobian is rank-deficient, parameter dependency exceeds `0.9999`, or a profile-likelihood bound reaches a plateau; ambiguous or rank-deficient fits omit invalid CIs, and 4PL asymptotes require concentrations extending beyond both bend points. The checklist also warns when dependency exceeds `0.99`, $|g_1| > 1.0$, or $R^2$ falls below a configured threshold.
- **Robust regression:** Under robust Cauchy fitting, parametric covariance, confidence intervals, and bands are deliberately omitted.
- **Pre-summarized data & safety caps:** [Pre-summarized XY subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N) are fitted using exact sufficient statistics. Custom equations enforce strict execution caps (`4,096` AST nodes and `50,000` ODE steps per point; see [Custom DSL and ODE caps](../fitting.md#custom-dsl-and-ode)).

### Defaults {#nonlinear-regression-defaults}

| Setting | Default |
|---|---|
| Fitting method & weighting | Least squares (`least_squares`), unweighted (`weighting = none`), observed-*Y* weighting basis when weighted |
| Confidence intervals & SEs | Profile-likelihood 95% CIs (`profile_likelihood_ci = true`); asymptotic SEs hidden under profile CIs (shown under Wald CIs) |
| Replicates, tolerances & iterations | Individual replicates (`individual_replicates`), default MINPACK strictness, `max_iters = 1000` (hard cap `50,000`) |
| Outputs & bands | 95% confidence bands on, Residuals tab on; prediction bands, covariance tab, normality/runs, lack-of-fit, homoscedasticity, and interpolation off |

See [Solver and fitting defaults](../fitting.md#fitting-defaults) for complete solver and diagnostics defaults.

### References & verification

- **References:** Bates & Watts (1988); Seber & Wild (1989); Motulsky & Christopoulos (2004); Venzon & Moolgavkar (1988); Motulsky & Brown (2006); Moré (1978); Hairer, Nørsett & Wanner (1993).
- **Verification:** Verified against NIST StRD Nonlinear Least Squares benchmarks, R (`stats::nls`, `stats::lm`), and high-precision mpmath references ([verification overview](../../evidence/overview.md); see [Curve fitting verification](../fitting.md#oracle-verification)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `fit.run` with `kind` set to `nonlinear` (preferred), `nonlinear_regression`, `curve_fit`, `fit`, `custom_equation`, `custom_dsl`, or any built-in equation ID (such as `log_agonist_vs_response_4pl` or `michaelis_menten`).
- **Key options:** `equation_id`, `custom_dsl`, `plot_distribution`, `method` (`least_squares`, `poisson_deviance`, `robust_cauchy`, `rout_outlier_elimination`), `outlier_handling`, `emit_cleaned_data_tab`, `fdr_q_percent` (default `1.0`, max `50.0`), `weighting`, `weighting_power`, `weighting_source`, `parameter_rules`, `replicate_fit_mode`, `convergence_strictness`, `max_iters` (default `1000`, max `50,000`), `mv_y_columns`, `x_range_filter`, `y_range_filter`, `plot_function_only`, `plot_x_min`, `plot_x_max`, `profile_likelihood_ci` (default `true`), `show_standard_errors`, `identify_unstable_parameters`, `identifiability_mode`, `flag_r_squared_below`, `fit_flag_rules`, `summary_parameter`, `create_summary_graph`, `output_significant_digits`, `confidence_bands`, `prediction_bands`, `interpolate_unknowns`, `replicates_lack_of_fit_test`, `normality_of_residuals`, `homoscedasticity_test`, `emit_extra_gof`, `emit_residuals_tab`, `emit_covariance_tab`, `comparison`, `comparison_question`, `comparison_method`, `prefer_well_defined_fit`, `alternative_equation_id`, and `shared_parameter_comparison`.
- **Full wire schema:** See [Analysis Registry: `nonlinear-regression`](../registry/tables.html#analysis-kind-nonlinear-regression), [Curve fitting reference](../fitting.md), and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Simple logistic regression {#analysis-simple-logistic-regression}

### Overview & when to use

Use simple logistic regression to model a binary outcome $Y \in \{0, 1\}$ against a single continuous predictor $X$, $\ln\!\left(\frac{P(Y=1 \mid X)}{1 - P(Y=1 \mid X)}\right) = \beta_0 + \beta_1 X$. Open it from **Analyze › Analyze…** under **XY & Regression**. It works with **XY** tables containing a single $Y$ subcolumn.

Rows that have an $X$ value and a blank $Y$ receive predicted probabilities and confidence intervals automatically. Two-sided confidence bands are back-transformed through the inverse logit onto the sigmoid curve.

### Reported outputs & interpretation

- **Parameters and CIs:** $\hat{\beta}_0$ and $\hat{\beta}_1$ with asymptotic SEs, asymmetric profile-likelihood CIs, and Wald $Z$ and *P* values, plus odds ratios $e^{\hat{\beta}_0}$, $e^{\hat{\beta}_1}$ and the midpoint $X_{50} = −\hat{\beta}_0 / \hat{\beta}_1$ with profile-likelihood CIs (SE and Wald cells are intentionally blank for odds ratios and $X_{50}$).
- **Summary:** $N$, event and non-event counts, separation status, null and residual deviances $D_0$ and $D_1$, likelihood-ratio statistic $G^2 = D_0 - D_1 \sim \chi^2_1$, AIC, $\text{AIC}_c$, BIC, Tjur/Cox–Snell/Nagelkerke/McFadden pseudo-$R^2$, ROC AUC with DeLong SE and CI, and classification accuracy, sensitivity, and specificity at the chosen cutoff (default `0.5`).
- **Curve Coordinates** and **Interpolated Unknowns:** Empirical ROC curve coordinates, optional row-level predicted probabilities, and the fitted sigmoid overlay.

See [Analysis Registry: `simple-logistic-regression`](../registry/tables.html#analysis-kind-simple-logistic-regression) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Separation and rare events:** Detects constant $X$ (collinearity), complete separation, and quasi-complete separation and reports them explicitly instead of returning diverging estimates. Warns when the less frequent outcome has fewer than 10 events.
- **Input validation:** Rejects non-binary $Y$, all-zero or all-one outcomes, non-finite values, $N < 3$, non-XY tables, and XY tables with multiple subcolumns.
- **Open $X_{50}$ bounds:** Whenever $G^2 \le \chi^2_{1, 1-\alpha}$, the profile-likelihood confidence bounds for $X_{50}$ are reported as open.

### Defaults {#simple-logistic-defaults}

| Setting | Default |
|---|---|
| Row classification & bands | `emit_row_classification = true`, `confidence_bands = true` |
| Cutoff & curve resolution | `classification_cutoff = 0.5`, `plot_segments = 100` |

### References & verification

- **References:** Hosmer, Lemeshow & Sturdivant (2013); McCullagh & Nelder (1989); Tjur (2009); Albert & Anderson (1984); Heinze & Schemper (2002); Venzon & Moolgavkar (1988); DeLong, DeLong & Clarke-Pearson (1988).
- **Verification:** Verified against R (`stats::glm` binomial and `confint`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `simple_logistic` (preferred), `simple_logistic_regression`, `stats.simple_logistic`, or `xy_logistic`.
- **Key options:** `emit_row_classification` (default `true`), `confidence_bands` (default `true`), `classification_cutoff` in $(0, 1)$ (default `0.5`), `plot_x_min`, `plot_x_max`, and `plot_segments` (default `100`, max `10,000`).
- **Full wire schema:** See [Analysis Registry: `simple-logistic-regression`](../registry/tables.html#analysis-kind-simple-logistic-regression) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Passing–Bablok regression {#analysis-passing-bablok}

### Overview & when to use

Use Passing–Bablok regression to compare two quantitative assay methods when both *X* (reference assay) and *Y* (candidate assay) contain measurement error and outliers may be present. Open it from **Analyze › Analyze…** under **XY & Regression**. It fits the nonparametric errors-in-variables line $Y = \alpha + \beta X$ and works with **Column**, **XY**, and **Multiple Variables** tables.

### Reported outputs & interpretation

- **Summary** and **Parameters and CIs:** The slope $\hat{\beta}$ (shifted median of valid pairwise slopes $S_{ij} = (y_i - y_j)/(x_i - x_j) \ne −1$ with offset $K = \text{count}(S_{ij} < −1)$) and intercept $\hat{\alpha} = \text{median}(y_i - \hat{\beta} x_i)$, each with rank-based Passing–Bablok confidence intervals (clamped to extreme observed slopes for small samples). Also reports the CUSUM linearity test ($H$, test statistic, and *P* value).
- **Residuals:** Paired $X$, $Y$, fitted values, and vertical residuals ($Y - \hat{\alpha} - \hat{\beta} X$).

See [Analysis Registry: `passing-bablok`](../registry/tables.html#analysis-kind-passing-bablok) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Linearity and bias checks:** Runs the Passing–Bablok Kolmogorov-type CUSUM linearity test. The checklist notes whether the slope CI excludes 1 (indicating proportional bias) or the intercept CI excludes 0 (indicating systematic bias); judge clinical or assay importance from the full interval bounds.
- **Ties and sample limits:** Requires at least $n \ge 3$ complete pairs and raw (not pre-summarized) subcolumns. Exact duplicate points and slopes of $S_{ij} = −1$ are dropped symmetrically; the analysis fails if no valid slopes remain or only vertical ties remain.

### Defaults {#passing-bablok-defaults}

| Setting | Default |
|---|---|
| Assay columns | `x_column = 0` (reference assay), `y_column = 1` (candidate assay) |

### References & verification

- **References:** Passing & Bablok (1983); Passing & Bablok (1984) (*J. Clin. Chem. Clin. Biochem.* 22(6):431–445); Dufey (2020) (*Int. J. Biostat.* 16(2):20190157).
- **Verification:** Verified against an independent SciPy formulation (slope as the root of Kendall's $\tau$ between $X + Y$ and $Y - mX$ per Dufey 2020; CUSUM via two-sample Kolmogorov–Smirnov), R rank-order regression oracles, NIST Dataplot edge cases (tied $X$, slope $−1$, duplicates), and Monte Carlo false-positive checks against Passing & Bablok (1984, Table 1) ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `passing_bablok` (preferred) or `stats.passing_bablok`.
- **Key options:** `x_column` (0-based index of reference assay, default `0`) and `y_column` (0-based index of candidate assay, default `1`).
- **Full wire schema:** See [Analysis Registry: `passing-bablok`](../registry/tables.html#analysis-kind-passing-bablok) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Fit spline / LOWESS curve {#analysis-fit-spline-lowess}

### Overview & when to use

Use this analysis to draw a smooth model-free curve through XY data without assuming a parametric equation, sample curve coordinates, or interpolate unknowns nonparametrically ($Y$ from $X$, and $X$ from $Y$). Open it from **Analyze › Analyze…** under **XY & Regression**. It works with **XY** tables.

Available methods are natural cubic spline (default), Akima subspline, Reinsch smoothing spline (controlled by knot count or effective degrees of freedom $\text{df} = \text{tr}(S_\lambda) \in [2, G]$), Cleveland LOWESS (coarse `0.75`, medium `0.50`, fine `0.25`, or custom span with robustness iterations), and point-to-point interpolation.

### Reported outputs & interpretation

- **Summary:** Method, active point count $N$, distinct $X$ knot count $G$, polyline vertex count, domain bounds, RSS, and RMSE ($\sqrt{\text{RSS} / N}$). Smoothing splines add effective df and $\lambda$ (showing `Infinity (linear limit)` at $\text{df} = 2$); LOWESS adds span $f$ and robustness passes.
- **Curve Coordinates** (optional): Sampled $(X, Y)$ vertices for each dataset.
- **Interpolated Unknowns** (optional): Forward predictions (out-of-domain $X$ values are marked `Out of domain` without extrapolating) and inverse predictions solving $S(x) = y_{\text{unk}}$ (for non-monotonic curves, the smallest $X$ root is shown in the value cell and all crossings are listed in Status).

See [Analysis Registry: `fit-spline-lowess`](../registry/tables.html#analysis-kind-fit-spline-lowess) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Small-sample LOWESS warning:** The checklist warns when LOWESS runs on fewer than 20 active points because local regression neighborhoods contain few observations and estimates can be unstable.
- **Tied $X$ values:** Natural cubic splines, Akima curves, and point-to-point curves collapse tied $X$ values to $(x_g, \bar{y}_g)$; Reinsch smoothing splines weight tied $X$ means by multiplicity. On pre-summarized XY tables, row means are used.
- **Input validation:** Rejects non-finite inputs, fewer than 2 distinct $X$ values, out-of-range spans or df, and non-XY tables.

### Defaults {#spline-lowess-defaults}

| Setting | Default |
|---|---|
| Method & sampling | Natural cubic spline (`natural_cubic_spline`), `segment_count = 200` |
| LOWESS settings (when selected) | Medium preset (`f = 0.50`), `lowess_robustness_iters = 3` |
| Optional outputs | `emit_curve_coordinates_tab = false`, `interpolate_unknowns = false` |

### References & verification

- **References:** de Boor (1978); Akima (1970); Reinsch (1967); Hutchinson & de Hoog (1985); Cleveland (1979); Brent (1973).
- **Verification:** Verified against R (`stats::splinefun`, `stats::smooth.spline`, `stats::lowess`) and analytical benchmarks for Akima step overshoot ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `fit_spline_lowess` (preferred), `spline_lowess`, `spline`, `cubic_spline`, `natural_cubic_spline`, `akima`, `akima_subspline`, `smoothing_spline`, `lowess`, `point_to_point`, or `fit.spline_lowess`.
- **Key options:** `method` (`natural_cubic_spline`, `akima_subspline`, `smoothing_spline`, `lowess`, `point_to_point`), `segment_count` (`2..=10000`, default `200`; LOWESS uses at least $4N$ up to `10,000`), `smoothing_knots`, `smoothing_df`, `lowess_preset` (`coarse`, `medium`, `fine`), `lowess_fraction`, `lowess_robustness_iters` (default `3`, max `20`), `plot_x_min`, `plot_x_max`, `emit_curve_coordinates_tab`, and `interpolate_unknowns`.
- **Full wire schema:** See [Analysis Registry: `fit-spline-lowess`](../registry/tables.html#analysis-kind-fit-spline-lowess) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Area under the curve (AUC) {#analysis-area-under-curve}

### Overview & when to use

Use AUC to integrate XY curves by the linear trapezoidal rule, optionally restricted to a partial window $[x_{\min}, x_{\max}]$, relative to a fixed baseline (default $Y = 0$) or each series' first-point baseline $Y(\text{Start } X)$. Open it from **Analyze › Analyze…** under **XY & Regression**. It works with **XY** tables.

When an **XY** table contains replicate subcolumns, choose the replicate handling mode (`replicate_mode`) that matches your experimental design:

- **Per-subject longitudinal AUC (`per_subject`):** Integrates each replicate subcolumn independently as its own longitudinal subject trajectory (Matthews et al. 1990), emitting one AUC per subject for downstream group comparisons and summarizing each dataset with `n_subjects`, mean AUC, SD, SEM, and Student-*t* confidence interval. Use this for repeated measurements on the same subjects over time.
- **Cross-sectional independent cohorts (`independent_cohorts_bailer`):** Integrates the per-row mean curve and propagates analytical Bailer (1988) standard errors for signed net area when different independent subjects are sampled at each time point (synchronized with legacy `independent_time_points: true`).
- **Row mean only (`row_mean_only`):** Integrates the per-row mean curve without an AUC standard error (default for legacy saved projects where `replicate_mode` is omitted and `independent_time_points` is `false`).

The analysis also detects peaks above baseline (filtered by minimum peak height and minimum area fraction). The *X* column must contain finite numbers in your desired units (see the [Numeric-X contract](../tables.md#numeric-x-contract)).

### Reported outputs & interpretation

- **Summary:** Start *X*, End *X*, Span, *N* Points, Baseline, Positive Area, Negative Area, Net Area, Total Area, Bailer Net Area SE (in `independent_cohorts_bailer` mode when every knot has a finite SE) or per-subject summary (`n_subjects`, mean AUC, SD, SEM, Student-*t* CI in `per_subject` mode), Peak Count, Peak *X*, Peak *Y* (tallest qualifying peak, breaking ties by largest area then earliest *X*), and Status.
- **Descriptive Summary** (when peaks qualify): Per-peak coordinates, height above baseline, start/end *X*, area, and area fraction.
- **Analyzable Data:** A Multiple Variables summary sheet (one row per dataset, or one row per subject in `per_subject` mode) ready for downstream group comparisons or plate-map workflows.

See [Analysis Registry: `area-under-curve`](../registry/tables.html#analysis-kind-area-under-curve) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Partial-window interpolation & Bailer weights:** Window bounds must lie within the series' observed $X$ range (within relative tolerance $10^{-12}$). Bounds between data points are linearly interpolated; each clipped segment accumulates trapezoidal knot weights $w_i$ so that $\text{Var}(\text{Net Area}) = \sum_k w_k^2 \text{SE}_k^2$ remains exact even under a first-point baseline (where subtracting baseline interpolation weights keeps $\sum_k w_k = 0$).
- **Bailer SE availability:** Net Area SE applies only to signed Net Area in `independent_cohorts_bailer` mode and requires independent time points plus a finite SE at every contributing knot ($n \ge 2$ replicates or parametric summary subcolumns). Otherwise it stays blank with an explanatory diagnostic note.
- **Window mismatches & missing interior points:** Warns when series cover different effective windows. Missing or excluded interior rows are bridged linearly and counted in a note. Uncomputable series keep a row with an explanation in Status; the analysis fails only if no series succeeds.
- **Ties and validation:** Tied *X* values collapse to their arithmetic mean (pooling replicate SEM or summary moments). Text entries in *X* trigger a numeric-X warning. Invalid bounds ($x_{\min} \ge x_{\max}$), non-finite baselines, negative minimum peak height, out-of-range area fractions, and non-XY tables are rejected.

### Defaults {#auc-defaults}

| Setting | Default |
|---|---|
| Baseline | Fixed `Y = 0.0` (alternative: `first_point`) |
| Replicate mode (`replicate_mode`) | `row_mean_only` when omitted in saved/legacy specs (`independent_time_points = false`); choose `per_subject` for longitudinal repeated measures or `independent_cohorts_bailer` for cross-sectional Bailer SE |
| Integration window & peak filters | Full observed $X$ span (`x_min` and `x_max` unset), `min_peak_height = 0.0`, `min_area_fraction = 0.0` |

### References & verification

- **References:** Yeh & Kwan (1978) (*J. Pharmacokinet. Biopharm.* 6(1):79–98); Bailer (1988) (*J. Pharmacokinet. Biopharm.* 16(3):303–309); Matthews et al. (1990) (*BMJ* 300:230–235).
- **Verification:** Verified against R, SciPy, and exact closed-form benchmarks for partial windows, per-subject trajectories, and first-point knot weights ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `auc` (preferred), `area_under_curve`, or `transform.auc`.
- **Key options:** `baseline` (fixed value, default `0.0`, or `"first_point"`), `x_min`, `x_max`, `replicate_mode` (`row_mean_only`, `per_subject`, `independent_cohorts_bailer`), `independent_time_points` (legacy boolean kept synchronized with `independent_cohorts_bailer`; default `false`), `min_peak_height` (default `0.0`), and `min_area_fraction` in $[0, 1]$ (default `0.0`).
- **Full wire schema:** See [Analysis Registry: `area-under-curve`](../registry/tables.html#analysis-kind-area-under-curve) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Curve calculus (differentiate, integrate, smooth) {#analysis-curve-calculus}

### Overview & when to use

Use curve calculus to compute numerical first or second derivatives, cumulative trapezoidal integrals, or smoothed curves directly from an **XY** table. Open it from **Analyze › Analyze…** under **XY & Regression**.

Supported operations are:

- **First and second derivatives:** Shifted 3-point Lagrange quadratic differentiation on uniform or non-uniform grids.
- **Cumulative integral:** Cumulative trapezoidal integration above a chosen baseline (default `0.0`), starting at $(x_0, 0)$.
- **Smoothing:** Savitzky–Golay polynomial smoothing (odd window width strictly greater than polynomial order), moving average, or Cleveland LOWESS (span in $(0, 1]$ and robustness iterations).

### Reported outputs & interpretation

- **Summary:** Operation, point count, start/end *X*, min/max *Y*, and end *Y*.
- **Curve Values** (preview capped at `10,000` rows) and **Analyzable Data:** A full derived XY table you can graph directly or pass into AUC analyses. Smoothed curves (Savitzky–Golay, moving average, LOWESS) are for visual exploration or derivative/integral calculus only and should not be passed into linear or nonlinear regression (fit raw observations directly so residuals and standard errors remain valid).

See [Analysis Registry: `curve-calculus`](../registry/tables.html#analysis-kind-curve-calculus) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Replicate collapse:** Replicate and pre-summarized rows are collapsed to row means before computing the operation.
- **Tied *X* values:** Numerical differentiation rejects duplicate *X* values; cumulative integration collapses tied *X* values.
- **Parameter checks:** Validates that Savitzky–Golay windows are odd and strictly larger than the polynomial order, and that LOWESS spans lie in $(0, 1]$.

### Defaults {#curve-calculus-defaults}

| Setting | Default |
|---|---|
| Operation | First derivative (`first_derivative`) |
| Cumulative integral baseline | `0.0` |
| LOWESS robustness iterations | `3` (hard cap `20`) |

### References & verification

- **References:** Savitzky & Golay (1964); Gorry (1990); Cleveland (1979); Burden & Faires (2011) shifted Lagrange differentiation.
- **Verification:** Verified against R reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `curve_calculus` (preferred), `smooth_differentiate_integrate`, `differentiate`, `smooth`, or `transform.curve_calculus`.
- **Key options:** `operation` selects first derivative, second derivative, cumulative integral (`baseline`), Savitzky–Golay (`window`, `order`), moving average (`window`), or LOWESS (`span`, `robustness_iters` default `3`, max `20`).
- **Full wire schema:** See [Analysis Registry: `curve-calculus`](../registry/tables.html#analysis-kind-curve-calculus) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
