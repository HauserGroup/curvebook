# Curve fitting and nonlinear regression reference

<!-- Audience: Tier 2 Technical Reference (reference) — complete nonlinear regression algorithms, weighting formulas, constraints, diagnostics, DSL/ODE specs, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

This technical reference gives the regression objectives, weighting formulas, parameter constraints, uncertainty diagnostics, and custom equation/ODE rules used by CurveBook. For an interactive walkthrough of running a curve fit and viewing its live graph, start with [Your first curve fit](desktop-gui.md).

The [Parametric Equations Registry](registry/equations.html) lists all built-in models, their parameters, and their defaults. For sheet-level options and table compatibility, see [Nonlinear Regression](analyses/xy-regression.md#analysis-nonlinear-regression), [Linear Regression](analyses/xy-regression.md#analysis-linear-regression), [Simple Logistic Regression](analyses/xy-regression.md#analysis-simple-logistic-regression), and the [CLI and MCP command registry](registry/commands.html).

## Fitting methods and estimation objectives {#fitting-methods}

Nonlinear regression fits a parametric model $y = f(x; \theta) + \varepsilon$ to the active (non-excluded) observations. Inputs can be raw replicates or [pre-summarized XY subcolumns](tables.md#subcolumn-modes) (**Mean / SD / N**, **Mean / SEM / N**, or **Mean / %CV / N**). You can optionally restrict the fit to a sub-range of $X$.

Choose the fitting method that matches your data:

- **Least squares** for roughly Gaussian scatter.
- **Poisson deviance** for non-negative count data.
- **Robust Cauchy regression** to down-weight outliers without removing them.
- **ROUT outlier elimination** to flag outliers and refit the clean inliers.

> [!NOTE]
> Under weighted least squares, Poisson deviance, or replicate-moment weighting, the optimizer minimizes the weighted sum of squares. The reported residual sum of squares (RSS) and unweighted $R^2 = 1 - \text{RSS} / \text{TSS}$ remain in the original units of $Y$ (Motulsky & Christopoulos 2004).

### 1. Least squares

Least squares is the default method. Use it when scatter around the curve is roughly Gaussian, or becomes uniform after weighting. It minimizes the weighted sum of squared residuals:

$$SS_w(\theta) = w_1 (y_1 - \hat{y}_1)^2 + w_2 (y_2 - \hat{y}_2)^2 + \dots + w_N (y_N - \hat{y}_N)^2$$

- **Core optimizer:** Trust-region Levenberg–Marquardt (Levenberg 1944; Marquardt 1963; Moré 1978) solving each step by column-scaled QR decomposition of the augmented Jacobian $[J; \sqrt{\lambda} D]$. Steps are accepted when $\rho \ge 10^{-4}$, with active faces projected onto box bounds.
- **Tolerances and iteration limits:** Default stopping thresholds are $10^{-15}$ for relative residual reduction, $10^{-14}$ for parameter step, $10^{-13}$ for projected gradient cosine, and $10^{-4}$ for stalls. Convergence presets (**Default**, **Quick**, **Medium**, **Strict**) and a maximum iteration cap (default 1,000; hard cap 50,000) are configurable. Replicate subcolumns can be fitted as individual replicates (default) or as unweighted row means.
- **Warm start and rescue:** By default, a bounded Nelder–Mead simplex search (Nelder & Mead 1965; Lagarias et al. 1998) finds an initial basin and rescues stalled or non-finite starting points.
- **Jacobians:** Built-in models use analytical derivatives $df / d\theta_j$ where available. Other models, including custom equations, use central finite differences ($h = 10^{-6} \cdot \max(|\theta_j|, 1)$), switching to interior one-sided differences at active bounds (Nocedal & Wright 2006).

### 2. Poisson deviance

Use Poisson deviance for non-negative count data ($y_i \ge 0$) when the predicted mean $\hat{\mu}_i = f(x_i; \theta)$ is strictly positive. It minimizes the exact Poisson log-likelihood deviance (McCullagh & Nelder 1989):

$$D(\theta) = 2 \sum_{i=1}^{N} \left[ y_i \ln\left(\frac{y_i}{\hat{\mu}_i}\right) - (y_i - \hat{\mu}_i) \right]$$

A term with $y_i = 0$ contributes $2 \hat{\mu}_i$, keeping the objective smooth at zero counts.

- **Solver:** Iteratively reweighted least squares (IRLS; Green 1984) with working weights $1 / \hat{\mu}_i$, repeating inner trust-region Levenberg–Marquardt updates until the relative change in deviance drops below $10^{-10}$.
- **Domain guards:** Any negative observed count ($y_i < 0$) stops the fit with an invalid-weight error. Gaussian weighting options are ignored; Poisson deviance always uses the exact Poisson variance $V(\mu) = \mu$.
- **Inference:** Dispersion is fixed at $\phi = 1$, covariance comes from the asymptotic Fisher information, curve bands use two-sided normal $z$ quantiles, and $\text{AIC}_c$ and $\text{BIC}$ use the exact Poisson log-likelihood.

### 3. Robust Cauchy regression

Use robust Cauchy regression when outliers distort least-squares estimates and you want to down-weight extreme residuals without removing observations. This Lorentzian M-estimator minimizes a logarithmic loss (Motulsky & Brown 2006):

$$L(\theta) = \sum_{i=1}^{N} \ln\left(1 + \left(\frac{r_i}{\text{RSDR}}\right)^2\right)$$

The solver scales each residual by the robust standard deviation of the residuals (RSDR)—the 68.27th percentile of the weighted residual magnitudes, multiplied by $N / (N - K_{\text{free}})$. Every observation remains in the dataset.

The solver alternates recomputing Cauchy weights from current residuals and refitting, stopping when root-mean-square fitted values change by less than a fixed fraction of RSDR ($10^{-8}$ by default; $10^{-4}$ for Quick, $10^{-6}$ for Medium, $10^{-10}$ for Strict). Because convergence is measured relative to the scatter rather than the magnitude of $Y$, adding a constant to $Y$ does not shift the stopping point. If 60 passes are not enough, the fit reports that it reached the iteration limit. Under predicted-$Y$ weighting, an outer loop updates weights from the fitted curve for up to 25 passes.

> [!IMPORTANT]
> Under robust Cauchy regression, CurveBook intentionally suppresses parametric standard errors, confidence intervals, parameter dependency, and Hougaard skewness (shown as empty cells or open intervals), as well as residual SD ($S_{y.x}$), $\text{AIC}_c$, $\text{BIC}$, studentized residuals, replicate lack-of-fit tests, and confidence/prediction bands. Standard Gaussian linearization covariance is invalid under non-quadratic Cauchy loss. Best-fit parameters, unweighted $R^2$, and RSDR are still reported. Use ROUT only as an explicit sensitivity check when candidate outliers are suspected, and compare it against the all-data fit.

### 4. ROUT outlier elimination

Use ROUT to flag *candidate* outliers and run an exploratory sensitivity refit on the retained observations. CurveBook implements the three-stage ROUT procedure (Motulsky & Brown 2006):

1. **Robust Cauchy fit:** Fits the model with robust Cauchy regression to obtain a resistant baseline and computes RSDR from the base-weighted residuals $r_{w,i} = \sqrt{w_i} (y_i - \hat{y}_i)$. Any chosen weighting (such as $1/Y^2$) applies to this fit as well as to the two later stages.
2. **FDR screening of the extreme tail:** Assigns each residual a two-sided Student-*t* *P* value from $t_i = |r_{w,i}| / \text{RSDR}$. Benjamini–Hochberg (1995) step-up FDR control runs only on the 30% of observations furthest from the curve; the closest ~70% are never tested.
3. **Least-squares refit:** Refits the retained inliers by ordinary or weighted least squares, starting from the robust Cauchy parameters.

- **Candidate flags, false-flag rate, and post-selection caveat:** ROUT flags *candidate* outliers under the assumption that the model, weighting, and independence hold; even on clean Gaussian datasets, ROUT at $Q = 1\%$ produces false flags in roughly 1–3% of datasets. Parametric SEs, CIs, and bands after data-driven elimination are post-selection/exploratory and should always be compared against the all-data fit. Model comparisons (Extra-SS *F* or $\text{AIC}_c$) must use identical active observations across both models.
- **FDR threshold and modes:** The false discovery rate $Q$ defaults to 1% ($0 < Q \le 50\%$ in nonlinear regression; univariate column outlier detection allows up to 100%). You can eliminate flagged candidate outliers from the refit, identify and count them without removing them, or turn screening off. Optionally emit a cleaned data tab (without flagged candidates) for downstream analysis.
- **Weighting differs from the published method:** Motulsky & Brown (2006) leave the robust fit unweighted and apply weights only when screening and refitting. CurveBook weights all three stages. When $Y$ spans a wide range with constant %CV, an unweighted robust fit follows the largest values and can flag good low-$Y$ points. Without weighting, this difference does not arise.
- **Several low outliers:** Weights computed from observed $Y$ give falsely low points extra influence, so ROUT can miss several of them at once. Compute weights from predicted $Y$ instead.
- **Too few inliers:** If ROUT flags so many points that no residual degrees of freedom remain, the solver reports insufficient data or a non-converged warning. The diagnostics tab lists the coordinates and *q*-values of flagged outliers; the source [data table](concepts.md#cell-exclusions) is never modified.

### Optimizer status outcomes

| Status | Meaning |
|---|---|
| **Converged** | Stopping criteria met and Jacobian has full rank; the fit is identifiable. |
| **Ambiguous** | Objective converged, but the Jacobian is rank-deficient, dependency exceeds 0.9999, or the objective has an open plateau. |
| **Hit maximum iterations** | Iteration cap reached before strict stopping tolerances were met. |
| **Stalled** | Trust-region step cannot reduce the objective further. |
| **Diverged** | Objective became non-finite or exceeded numerical limits. |
| **Not fitted** | Curve plotted from entered parameters without running a regression (`plot_function_only`); fit statistics ($R^2$, DF, RSS) are omitted. |

## Weighting schemes and replicate summary moments {#weighting-and-moments}

Use weighting when experimental scatter grows or shrinks systematically with $Y$ or $X$ (for example, constant %CV across assay concentrations). Weighting applies to least-squares, Cauchy, and ROUT fits, and can be computed from fixed observed $Y$ values or updated iteratively from predicted $Y$ values. Weighting is ignored under Poisson deviance, and explicit cell-level weights take precedence when present. See also [Parametric Equations Registry: Weighting Schemes](registry/equations.html#weighting-schemes).

| Scheme | Formula | Error model and guard |
|---|---|---|
| **None (unweighted)** | $w_i = 1$ | Uniform absolute SD across $Y$. |
| **Relative ($1/Y^2$)** | $w_i = 1 / Y_i^2$ | Constant relative scatter (%CV); requires $Y_i \ne 0$. |
| **Inverse ($1/|Y|$)** | $w_i = 1 / |Y_i|$ | Variance proportional to mean response; requires $Y_i \ne 0$. |
| **General power ($1/|Y|^k$)** | $w_i = 1 / |Y_i|^k$ | Power-law variance with finite exponent $k$; requires $Y_i \ne 0$ when $k > 0$. |
| **Inverse $X$ ($1/|X|$)** | $w_i = 1 / |X_i|$ | Scatter proportional to $\sqrt{|X|}$; requires $X_i \ne 0$. |
| **Inverse $X^2$ ($1/X^2$)** | $w_i = 1 / X_i^2$ | Scatter relative to predictor magnitude; requires $X_i \ne 0$. |
| **Observed SD ($1/\text{SD}^2$)** | $w_i = 1 / \text{SD}_i^2$ | Empirical variance from pre-summarized data; requires $\text{SD}_i > 0$ in every active row. Avoid with few replicates per $X$ (empirical SDs are noisy; prefer model-based $1/Y^2$ or $1/|Y|$). |

If any weight is non-finite, has a zero denominator, or overflows, the fit stops with an impossible-weights error.

### Replicate summary subcolumns (**Mean / SD / N**, **Mean / SEM / N**, **Mean / %CV / N**)

When an XY table uses a [pre-summarized subcolumn mode](tables.md#subcolumn-modes) with sample size $N$, and neither explicit weights nor $1/\text{SD}^2$ weighting is selected, the solver reconstructs exact replicate sufficient statistics from $(\text{mean}_i, \text{SD}_i, n_i)$:

- Each row's weighted residual is scaled by $\sqrt{w_i \cdot n_i}$.
- Total sample size is $N = n_1 + \dots + n_M$.
- Pooled within-row variance adds $w_i (n_i - 1) \text{SD}_i^2$ to both weighted and unweighted residual sums of squares, so parameter estimates, SEs, $\text{AIC}_c$, and replicate lack-of-fit tests exactly match a fit to the raw replicates (Motulsky & Christopoulos 2004).

Under $1/\text{SD}^2$ weighting, each summary row contributes a single point with weight $1 / \text{SD}_i^2$ (requiring finite $\text{SD}_i > 0$).

## Parameter scopes, bounds, and dynamic hooks {#parameter-scopes}

Parameter rules let you fix known assay constants, enforce physical bounds, or share parameters across datasets in a global fit. Each rule targets a parameter by name (case-insensitive):

| Scope | Behavior and free parameters |
|---|---|
| **Local (default)** | Fits an independent value for each active dataset. |
| **Shared global** | Pools selected datasets and fits one shared value. |
| **Constant** | Fixes the parameter to a finite scalar in every dataset (0 free parameters). |
| **Hooked constant** | Reads a finite scalar from an Info constant or an up-to-date Result scalar. |
| **Per-dataset constant** | Fixes a constant for specific datasets while leaving unlisted datasets local. |
| **Column-title constant** | Parses a finite numeric constant from each dataset's column header. |

Parameter rule details and guards:

- **Hook validation:** A hooked constant fails if the referenced Info constant or Result scalar is missing, non-finite, or needs recalculation.
- **Column-title unit suffixes:** Column-title constants accept scientific notation and unit suffixes `M`, `mM`, `uM`, `nM`, `pM`, `fM`, `%`, `s`, `ms`, `min`, `h`, `Hz`, and `deg`. Unparseable headers stop the fit with an error.
- **Initial values and box bounds:** When no starting value is supplied, model heuristics compute initial guesses from each dataset (or pooled data for shared parameters). Lower and upper bounds must be finite ($\text{lower} \le \text{upper}$) and intersect the model's intrinsic domain; setting $\text{lower} = \text{upper}$ fixes the parameter.
- **Relational constraints:** The solver enforces pairwise parameter inequalities directly (such as `KFast > KSlow` in two-phase decay or `KdLo > KdHi` in two-site binding). Custom equations can declare inequalities in a `[Constraints]` section.
- **Derived-scalar uncertainty & log-scale parameterisation:** Built-in dose–response and binding models parameterise positive lognormal constants on the log scale (`LogEC50`, `LogIC50`, `LogKd`, `LogKi`) and back-transform to asymmetric confidence intervals. Derived scalars from built-in models and custom `[Transforms]` sections (such as $\text{EC}_{50} = 10^{\log\text{EC}_{50}}$, $K_B = 10^{-\text{p}K_B}$, $t_{1/2} = \ln(2)/K$, $\text{Span} = \text{Top} - \text{Bottom}$, and logistic/Gompertz inflection points) report propagated SEs and CIs via exact monotonic endpoint mapping or the multi-parameter delta method. Derived $\text{EC}_{50}$/$\text{IC}_{50}$ values are *relative* to the fitted asymptotes unless absolute response targets are specified, and in 5PL models the location parameter $c$ is not $\text{EC}_{50}$.
- **Model default rules:** Some built-in equations apply default rules unless overridden—for example, centered polynomials fix `XCenter` at the sample mean $\bar{x}$ of active predictors for numerical conditioning.

## Parameter uncertainty, diagnostics, and safeguards {#uncertainty-and-diagnostics}

### Profile-likelihood and Wald confidence intervals

Nonlinear parameter estimates often have asymmetric uncertainty distributions, so CurveBook reports profile-likelihood confidence intervals by default instead of symmetric Wald limits.

- **Wald asymptotic covariance:** For least squares, $\text{Cov}(\hat{\theta}) = s_w^2 (J^T J)^{-1}$ with $s_w^2 = SS_w / \text{df}$ and $\text{df} = N - K_{\text{free}}$. For Poisson deviance, $\text{Cov}(\hat{\theta}) = (J^T W J)^{-1}$ with $W = \text{diag}(\hat{\mu}_i)$. Symmetric Wald intervals use Student $t_{\text{df}, \alpha/2}$ for least squares and normal $z_{\alpha/2}$ for Poisson.
- **Venzon–Moolgavkar (1988) profile-likelihood intervals (default):** For each free parameter $\theta_j$, CurveBook re-optimizes the nuisance parameters $\theta_{-j}$ and brackets the profile-likelihood root with Brent's method to solve:

$$SS_{\text{prof}}(\theta_j) = SS_{\text{min}} \cdot \left(1 + \frac{1}{\text{df}} F_{1 - \alpha}(1, \text{df})\right)$$

Under Poisson deviance, the threshold is a deviance increase of $\Delta D(\theta_j) = \chi^2_{1, 1 - \alpha}$. If the profile reaches a bound, search horizon, or flat plateau before crossing the threshold, CurveBook reports an open (unbounded) endpoint rather than falling back to symmetric Wald limits (Bates & Watts 1988; Seber & Wild 1989).

### Hougaard Skewness ($g_1$)

Hougaard's (1985) third-order skewness $g_1$ measures how closely a parameter's sampling distribution behaves like a linear model. When $1 \le K_{\text{free}} \le 10$, $\text{df} > 0$, and the fit is identifiable, CurveBook computes $g_1$ for each parameter:

- $|g_1| < 0.1$: effectively linear behavior; Wald and profile intervals agree closely.
- $0.1 \le |g_1| < 0.25$: mild parameter-effects nonlinearity.
- $0.25 \le |g_1| \le 1.0$: substantial skewness; asymmetric profile-likelihood intervals are materially more accurate.
- $|g_1| > 1.0$: extreme nonlinearity; CurveBook adds a warning to the diagnostic checklist.

### Collinearity and fit identifiability

Bates & Watts dependency measures how much collinearity with other parameters inflates a parameter's variance:

$$R_j^2 = 1 - \frac{1}{(J^T J)_{jj} \cdot [(J^T J)^{-1}]_{jj}}$$

- **Collinearity warning:** Dependency above 0.99 adds a warning on the parameter and in the diagnostic checklist.
- **Identifiability reporting and Output → Advanced:** By default, covariance-level rank deficiency and extreme collinearity (dependency > 0.9999) are still detected safely (omitting invalid CIs on ambiguous or rank-deficient fits), while full greedy Hessian identifiability checks are opt-in. Note that well-defined 4PL plateaus require concentrations extending beyond both bend points. When identifiability checks were not run, the diagnostic checklist notes this and points to **Output** → **Advanced** in the fit parameters dialog, where you can choose **Unstable** (greedy Hessian condition-number reduction), **Ambiguous** (dependency/rank criterion), or **Report all** alongside the $R^2$ flagging threshold, parameter covariance tab, standard-error visibility override, automated six-rule quality flags, summary parameter graph, output significant digits, and *P*-value formatting.
- **Active parameter constraints and boundary-hit CIs:** When box bounds, constants, or relational constraints are active without pinning an estimate, the checklist records an informational **Active parameter constraints** summary. Whenever a parameter converges onto a configured bound, the checklist raises a **Constraint boundary reached** warning naming the parameter and bound kind, and explains that one-sided or open profile-likelihood confidence bounds on boundary-pinned parameters reflect the active constraint rather than model unidentifiability.
- **Standard errors and batch quality flags:** By default, standard errors are hidden when asymmetric profile-likelihood CIs are shown and displayed when symmetric Wald CIs are selected (you can override this under **Output** → **Advanced**). Automatic batch quality rules can flag fits based on $R^2$, *N*, dependency, residual normality, runs or lack-of-fit tests, and outlier counts.

### Residual diagnostics, range filters, and threshold alerts

- **Predictor range filter:** Restrict the fit to active rows within $[x_{\text{min}}, x_{\text{max}}]$ (either side may be left open). Linear and simple logistic regression can draw the curve over a separate display range; for nonlinear fits, that range is available through automation only.
- **Unweighted $R^2$ alert:** Set an optional threshold in $[0, 1]$ to add a checklist warning whenever unweighted $R^2$ falls below it. Do not judge or compare nonlinear fit quality by $R^2$ alone (Spiess & Neumeyer 2010); pair $R^2$ with residual SD ($S_{y.x}$), residual plots, the runs test, and parameter correlations.
- **Internally studentized residuals:** Computed as $e_i = r_{w,i} / (s_w \sqrt{1 - h_{ii}})$ from tangent-plane leverage $h_{ii} = J_i (J^T J)^{-1} J_i^T$ (Cook & Weisberg 1982) when identifiable and $K_{\text{free}} \le 64$; otherwise plain standardized residuals $r_{w,i} / s_w$ are reported.
- **Replicates lack-of-fit test:** Partitions residual variance (or deviance) at replicated $X$ values into pure error and lack of fit, reporting *F* and *P* while accounting for weighting, Poisson deviance, and summary moments.
- **Runs test:** Runs a Wald–Wolfowitz runs test along ascending $X$ (dropping zero residuals), reporting a one-sided *P* value for too few runs (exact for small samples, continuity-corrected normal for large samples).
- **Normality and homoscedasticity tests:** Tests weighted or Pearson residuals with Shapiro–Wilk ($3 \le n \le 5000$), Anderson–Darling, and Lilliefors Kolmogorov–Smirnov (using D'Agostino–Pearson $K^2$ when $n > 5000$), plus Spearman rank correlation of $|r_{w,i}|$ with $\hat{y}_i$ ($n \ge 3$).
- **Goodness-of-fit metrics:** Least-squares fits report unweighted $R^2$, RSS, weighted SS, and residual SD ($S_{y.x}$); optional extended metrics add adjusted $R^2$, RMSE, and Willett & Singer (1988) weighted goodness-of-fit metrics. Poisson deviance fits also report negative log-likelihood, residual deviance, pseudo-$R^2$, Pearson $\chi^2$, and dispersion ratio.
- **Bands and AUC:** Delta-method confidence bands for the mean and prediction bands for single observations are sampled along the curve (default 256 segments; see [Graphs and page layouts](graphs.md)), alongside trapezoidal AUC for both the fitted curve and empirical data.

> [!NOTE]
> Every assumption checklist item in CurveBook is diagnostic only. It reports objective metrics and methodological limits without recommending alternative models or transformations (see [Statistical analyses reference](analyses.md#shared-settings-and-execution)).

## Model comparison and interpolation of unknowns {#comparison-and-interpolation}

### Comparing models

Use the extra-sum-of-squares *F*-test (or deviance likelihood ratio test) when one model is a simpler, nested case of the other. Use $\text{AIC}_c$ to compare nested or non-nested models fitted to identical active data and weights. Choose the comparison method before inspecting the fits; $\text{AIC}_c$ ranks relative model support rather than testing statistical significance (never describe an $\text{AIC}_c$ comparison as "statistically significant" or "rejecting" a model).

1. **Nested extra-sum-of-squares *F*-test:** Compares a simpler constrained, alternative, or globally shared model against the fuller model ($\text{df}_1 > \text{df}_2$):

$$F = \frac{(SS_{\text{null}} - SS_{\text{alt}}) / (\text{df}_{\text{null}} - \text{df}_{\text{alt}})}{SS_{\text{alt}} / \text{df}_{\text{alt}}}$$

Under Poisson deviance or likelihood-ratio mode, CurveBook compares the deviance difference $\Delta D$ against $\chi^2_{\Delta \text{df}}$. When weighting by predicted $Y$, the extra-sum-of-squares *F*-test is disallowed; use the likelihood ratio test or $\text{AIC}_c$ instead.

2. **Corrected Akaike Information Criterion ($\text{AIC}_c$):** Requires identical active data and weights for both models (Burnham & Anderson 2002):

$$\text{AIC}_c = N \ln\left(\frac{SS_w}{N}\right) + 2 (K + 1) + \frac{2 (K + 1)(K + 2)}{N - K - 2}$$

Under predicted-$Y$ weighting, $\text{AIC}_c$ and the likelihood ratio test include the heteroscedastic log-weight normalizing term $-\sum_i n_i \ln w_i$. For Poisson deviance, $\text{AIC}_c = -2 \ln L + 2K + \frac{2K(K+1)}{N - K - 1}$ where $K$ excludes fixed constants. CurveBook also reports $\Delta \text{AIC}_c$, normalized Akaike weights, and the evidence ratio. $\text{AIC}_c$ is not available under robust Cauchy regression.

### Forward prediction and inverse interpolation

When unknown interpolation is enabled, each `(X, blank)` row receives a predicted $\hat{Y}$, and each `(blank, Y)` row receives an $\hat{X}$ solved numerically by bracketed Brent and damped Newton root finding.

- **Curve-mean and replicate intervals:** Delta-method curve variance $\sigma_{\text{mean}}^2(x) = g(x)^T \text{Cov}(\hat{\theta}) g(x)$ gives curve-mean intervals (**Interpolated Mean X**). Adding observation scatter, $\sigma_{\text{pred}}^2(x) = \sigma_{\text{mean}}^2(x) + s_w^2 / w(x)$, gives inverse prediction intervals for a single replicate (**Interpolated Replicates**) whenever $s_w > 0$. Both propagate standard errors as $\text{SE}(\hat{X}) = \sigma / |df / dX|$ at $\hat{X}$.
- **Extrapolation and no-root guards:** Rows with $X$ outside $[X_{\text{min}}, X_{\text{max}}]$, or target $Y$ outside the curve's monotonic range, are flagged **Extrapolated**. Rows with no real root (such as $Y$ beyond a 4PL asymptote) are left empty.
- **Flat curve regions and 4PL vs. 5PL calibration:** Even inside the calibrated range, a small change in response on a flat part of the curve yields a wide concentration interval because $\text{SE}(\hat{X}) = \sigma / |df / dX|$ grows as the local slope flattens (Cumberland et al., 2015). If both 4PL and 5PL are plausible for an assay, fit both to the same standards on the same response scale and weighting scheme, then compare back-calculated concentrations or held-out control errors where your unknowns fall.

## Custom equation DSL and first-order ODE models {#custom-dsl-and-ode}

User-defined nonlinear equations compile into a sandboxed evaluator and use central finite-difference Jacobians. The language supports explicit equations, dataset-specific branches, implicit equations solved by root finding, initial-value rules, derived transforms, and first-order ODEs.

### Grammar, sections, and precedence

An equation consists of newline-separated statements organized into optional sections: `[Equation]` (default), `[InitialValues]`, `[Constraints]`, and `[Transforms]`. Line comments start with `;`, `//`, or `#`.

**Operator precedence (highest to lowest):**

1. Parentheses `(...)`, numeric literals, variable and parameter identifiers, and function calls `f(...)`
2. Exponentiation `^` or `**` (right-associative; binds tighter than prefix unary operators: `-X^2` parses as `-(X^2)` and `X^-2` parses as `X^(-2)`)
3. Prefix unary `+`, `-`, `!` (`NOT`)
4. Multiplicative `*`, `/`, `%` (left-associative)
5. Additive `+`, `-` (left-associative)
6. Comparisons `==`, `=`, `!=`, `<>`, `<`, `<=`, `>`, `>=`
7. Logical `&&` (`AND`), then `||` (`OR`)

**Statement forms:**

- **Explicit assignment:** `Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))` (a bare right-hand-side expression also works).
- **Local helper variables:** Define helpers such as `span = Top - Bottom` before the target `Y = ...` line.
- **Conditional branching:** `IF(cond, then_expr, else_expr)`.
- **Dataset-specific lines (`<A>`, `<B>`, `<A:C>`, `<2>`):** Prefix a line with angle brackets containing column letters, 1-based dataset indices, or ranges so shared fits can assign different expressions to different datasets.
- **Initial-value rules (`[InitialValues]`):** Compute starting values from active `(X, Y)` points and numeric column titles using summary tokens: `YMIN`, `YMAX`, `XMIN`, `XMAX`, `XMID`, `YMID`, `XATYMIN`, `XATYMAX`, `XATY50`, `XATYMID`, `YATXMIN`, `YATXMID`, `YATXMAX`, `SPAN`, `SIGN`, `INITIALVALUE`, `MEANCOLUMNTITLE`, `LOGMEANCOLUMNTITLE`, `SLOPEATXMIN`, `SLOPEATXMID`, and `SLOPEATXMAX`.
- **Derived scalar transforms (`[Transforms]`):** Post-fit expressions (such as `EC50 = 10^LogEC50`) evaluated at the converged estimates and reported in summary tabs.
- **Built-in constants and predictors:** Predictor `X` (or `T` for ODE time, and `X1`, `X2`, … for multiple predictors), response `Y`, dataset index `DS` or `DATASET`, and constants `PI`, `E`, `LN2`, `LN10`, `SQRT2`, `INF`, `NAN`.

### Built-in DSL functions

| Category | Supported identifiers (case-insensitive) |
|---|---|
| Elementary and arithmetic | `abs`, `sqrt`, `cbrt`, `sqr`, `exp`, `exp10`, `ln` (`loge`), `log` (`log10`), `log2`, `pow(a,b)`, `mod(x,y)`, `hypot(a,b)`, `min(a,b,...)`, `max(a,b,...)`, `clamp(x,lo,hi)`, `fact(n)`, `perc(x)`, `deg(rad)`, `rad(deg)`, `is_defined(x)` |
| Rounding and sign | `floor`, `ceil`, `round`, `trunc` (`int`), `sign` (`sgn`) |
| Trigonometric and inverse | `sin`, `cos`, `tan`, `asin`, `acos`, `atan` (`arctan`), `atan2(y,x)` |
| Hyperbolic and inverse | `sinh`, `cosh`, `tanh`, `asinh`, `acosh`, `atanh` |
| Error, Faddeeva, Voigt, and Dawson | `erf`, `erfc`, `erfcx(x)`, `erfinv(x)` (`erf_inv`), `erfcinv(q)` (`erfc_inv`), `erfi(x)`, `dawson(x)`, `voigt(x, sigma, gamma)` (`voigt_profile`), `faddeeva_re(x, y)`, `faddeeva_im(x, y)` |
| Normal and probability | `logit(p)`, `probit(p)`, `normcdf` (`zdist`), `normpdf` (`zpdf`), `norminv` (`zinv`), 3-arg `normdist(x,mean,sd)` / `norminv(p,mean,sd)` / `normpdf(x,mean,sd)`, `tdist(t,df)` / `tinv(p,df)` / `tpdf(t,df)`, `fdist(f,df1,df2)` / `finv(p,df1,df2)` / `fpdf(f,df1,df2)`, `chidist(x2,df)` / `chisqc(x2,df)` / `chiinv(p,df)`, `binomial(k,n,p)` |
| Gamma, Beta, and polygamma | `gamma`, `lngamma` (`gammaln`, `lgamma`), `beta(a,b)`, `lnbeta(a, b)` (`betaln`), `ibeta(a,b,x)`, `igamma(a,x)`, `igammac(a,x)`, `digamma` (`psi`), `trigamma(x)`, `polygamma(m, x)`, `pochhammer(a, n)`, `lnfact(n)` (`lnfactorial`, `factln`), `lnchoose(n, k)` |
| Lambert W | `lambertw(x)` (`lambertw0`, `lambert_w0`), `lambertwm1(x)` (`lambert_wm1`), `lambertw0_offset(delta)` (`lambert_w0_branch_offset`), `lambertwm1_offset(delta)` (`lambert_wm1_branch_offset`) |
| Exponential and trigonometric integrals | `expint_e1(x)` (`e1`), `expint_e1_scaled(x)` (`e1x`), `expint_ei(x)` (`ei`), `expint_en(n, x)` (`expint`), `expint_en_scaled(n, x)`, `si(x)` (`sine_integral`), `ci(x)` (`cosine_integral`) |
| Bessel and spherical Bessel | `besselj0` (`j0`), `besselj1` (`j1`), `besselj(nu, x)` (`besseljn`, `jn`, `besselj_nu`), `bessely0` (`y0`), `bessely1` (`y1`), `bessely(nu, x)` (`besselyn`, `yn`, `bessely_nu`), `besseli0` (`i0`), `besseli1` (`i1`), `besseli(nu, x)` (`besselin`, `besseli_nu`), `besselk0` (`k0`), `besselk1` (`k1`), `besselk(nu, x)` (`besselkn`, `besselk_nu`), `besselix(nu, x)` (`besseli_scaled`, `besseli_nu_scaled`), `besselkx(nu, x)` (`besselk_scaled`, `besselk_nu_scaled`), `sph_besselj(n, x)` (`spherical_bessel_j`), `sph_bessely(n, x)` (`spherical_bessel_y`), `sph_besseli(n, x)` (`spherical_bessel_i`), `sph_besselk(n, x)` (`spherical_bessel_k`) |
| Orthogonal polynomials | `legendre_p(n, x)`, `legendre_p_deriv(n, x)`, `chebyshev_t(n, x)`, `chebyshev_u(n, x)`, `clenshaw_chebyshev(x, c0, ...)`, `laguerre_l(n, x)` / `laguerre_l(n, alpha, x)`, `hermite_h(n, x)`, `hermite_he(n, x)` |
| Hypergeometric | `hyp1f1` (`hypgeometricm`), `hyp2f1` (`hypgeometricf`), `confluent_u` (`hypgeometricu`) |

Special-function rules and notes:

- **Real-order Bessel support:** `besselj`, `bessely`, `besseli`, `besselk`, `besselix`, and `besselkx` accept real orders $\nu$ (integer orders match standard integer-order Bessel definitions).
- **Integer orders and variadic forms:** `polygamma`, `pochhammer`, `expint_en`, `expint_en_scaled`, spherical Bessel functions, and orthogonal polynomials require exact non-negative integer orders within safety bounds; `lnfact` and `lnchoose` require exact non-negative integers. `clenshaw_chebyshev(x, c0, ...)` takes `x` followed by one or more Chebyshev coefficients (`c0`, `c1`, …). `laguerre_l` defaults to $\alpha = 0$ when given two arguments.
- **Short function aliases vs. parameters:** Bare identifiers such as `e1`, `ei`, `si`, or `ci` without parentheses remain free model parameters; write `e1(X)` or `si(X)` to invoke the function.

### Implicit equations (`LHS = RHS`)

Whenever `Y` appears on both sides or the left-hand side is not plain `Y`, CurveBook solves $F(X, Y; \theta) = \text{LHS} - \text{RHS} = 0$ by scanning multi-decade probe grids outward from 0 to bracket a sign change, refining with safeguarded Brent root finding (relative tolerance $10^{-13}$), and falling back to damped Newton iteration if no bracket is found.

### First-order ODE models (`dY/dX` / `dY/dT` / `D(Y, X)`)

Write a first-order ODE as a derivative line (such as `dY/dX = -k * Y`, `dY/dT = r * Y * (1 - Y / K)`, or `D(Y, X) = ...`) paired with an initial condition (`Y(0) = Y0` or `Y(t0) = expr`; `Y0 = ...` defaults to $t_0 = 0$).

- **Integrator:** Adaptive embedded 5(4) Dormand–Prince RK45 (Dormand & Prince 1980) with relative tolerance $10^{-8}$ and mixed error control $\text{err} \le \text{atol} \cdot y_{\text{ref}} + \text{rtol} \cdot \max(|y|, |y_{\text{new}}|)$ (Hairer, Nørsett & Wanner 1993 §II.4), supporting both forward ($t_{\text{end}} > t_0$) and backward ($t_{\text{end}} < t_0$) integration.
- **Trajectory cache:** Observations are sorted by ascending $X$ so continuous trajectories are reused across points and overlays.

### Sandboxed DSL and ODE resource limits

Every custom equation runs inside strict compile-time and runtime safety limits (up to 1 MiB source, 128 nesting levels, and bounded evaluation steps) so malformed expressions cannot cause unbounded recursion or runaway computation. ODE models likewise enforce per-point and per-fit adaptive step budgets and stop cleanly with a clear error if an integration diverges or becomes excessively stiff.

### Reusable user equation library and theoretical distribution plotting

- **User equation library:** Save, list, inspect, clone from any built-in model, and delete reusable custom equations (stored atomically in your CurveBook configuration folder). See the [CLI and MCP command registry](registry/commands.html) for automation commands.
- **Theoretical distribution plotting (automation only):** Plot exact theoretical probability curves without fitting data—continuous PDF/CDF curves (Normal, Student *t*, Fisher *F*, Chi-square) with optional lower-tail, upper-tail, two-tailed, or between-bounds shading, and discrete PMF/step-CDF curves (Binomial, Poisson)—with optional parameter hooks from Info or Result sheets.

## Solver and fitting defaults {#fitting-defaults}

New nonlinear, linear, logistic, and spline/LOWESS curve fits start with the defaults below (saved analyses preserve their stored settings):

| Setting | Default | Alternatives |
|---|---|---|
| Nonlinear fitting objective | Least squares (trust-region Levenberg–Marquardt) | Poisson deviance, Robust Cauchy, ROUT outlier elimination |
| Confidence intervals (nonlinear) | Profile-likelihood (Venzon–Moolgavkar, 95%) | Symmetric Wald-*t* (90%, 95%, 99%, or custom level) |
| Standard error column (nonlinear) | Hidden under profile-likelihood CIs; shown under Wald CIs | Explicit override in **Output** → **Advanced** |
| Weighting scheme & source | None (unweighted), static observed *Y* when weighted | $1/Y^2$, $1/|Y|$, $1/|Y|^k$, $1/|X|$, $1/X^2$, $1/\text{SD}^2$; predicted-*Y* IRLS |
| Replicate handling (linear & nonlinear) | Individual replicates | Row means only |
| Convergence strictness & iteration cap | Default (MINPACK machine tolerances), `max_iters = 1000` (hard cap `50,000`) | Quick, Medium, Strict |
| ROUT outlier threshold ($Q$) | `1.0`% (when ROUT is enabled; range `(0, 50]`% in curve fitting) | Identify & count only, or eliminate and refit |
| Curve bands & diagnostics (nonlinear) | 95% confidence bands on, Residuals tab on; prediction bands, covariance tab, normality/runs, lack-of-fit, homoscedasticity, and interpolation off | Toggle individually in **Output** and **Output** → **Advanced** |
| Identifiability mode (nonlinear) | Safe covariance-level guard (greedy check off until selected) | Unstable, Ambiguous, or Report all in **Output** → **Advanced** |
| Simple linear regression | Ordinary least squares (Model I), unconstrained intercept, 95% pointwise confidence bands on, `plot_segments = 100` | Deming Model II ($\lambda = 1$ default, explicit SDs, ratio, or duplicates), fixed point / origin, Working–Hotelling bands, prediction bands, interpolation |
| Simple logistic regression | 95% confidence bands on, Row Classification tab on, `classification_cutoff = 0.5`, `plot_segments = 100` | Custom cutoff in `(0, 1)`, custom plot range |
| Spline / LOWESS | Natural cubic spline, `segment_count = 200`; LOWESS Medium (`f = 0.50`), 3 robustness passes | Akima subspline, Reinsch smoothing spline, LOWESS (Coarse `0.75`, Fine `0.25`, custom), dense point-to-point |

## Published references and oracle verification {#oracle-verification}

Every fitting algorithm and built-in curve model is verified offline against public benchmark datasets, primary literature, and independent reference implementations (NIST StRD, R, SciPy, statsmodels, and high-precision `mpmath`). See the [Verification Overview on GitHub](https://github.com/HauserGroup/curvebook/blob/main/docs/evidence/overview.md) for the complete ledger and tolerances.

- **NIST StRD nonlinear benchmarks:** Parameter estimates, asymptotic SEs, RSS, and residual SDs match certified Lower, Average, and Higher difficulty benchmarks from both starting points.
- **Pharmacology, binding, and enzyme kinetics:** Dose–response 4PL/5PL (Motulsky & Christopoulos 2004; Gottschalk & Dunn 2005; Liao & Liu 2009), Gaddum–Schild antagonism (Arunlakshana & Schild 1959; Colquhoun 2007), Black–Leff operational agonism (Black & Leff 1983), Christopoulos–Kenakin allosteric modulation (Christopoulos & Kenakin 2002), Cheng–Prusoff and Swillens binding (Cheng & Prusoff 1973; Swillens 1995), and Michaelis–Menten, Hill, Haldane, and Morrison enzyme kinetics (Cornish-Bowden 1974; Morrison 1969).
- **Growth, peaks, and radiobiology:** Multi-phase exponentials, Verhulst (1838) logistic, Hodgkin–Huxley (1952) Boltzmann sigmoid, Gompertz (1825), Watts–Bacon (1974) smooth hinge, Limpert et al. (2001) lognormal, cumulative Gaussian, Lorentzian, Weibull (1951), and Linear–Quadratic radiobiology (Chadwick & Leenhouts 1973; Brenner 2008).
- **Inference, robust methods, weighting, and ODEs:** Venzon–Moolgavkar (1988) profile-likelihood intervals, Bates & Watts (1988) / Seber & Wild (1989) linearization, Hougaard (1985) skewness, Cook & Weisberg (1982) leverage residuals, Burnham & Anderson (2002) $\text{AIC}_c$, Motulsky & Brown (2006) ROUT, Sebaugh (2011) identifiability, Deming (1943) / Linnet (1990), Wedderburn (1974) / McCullagh & Nelder (1989) quasi-likelihood weighting, Brent (1973) root finding, and Hairer, Nørsett & Wanner (1993) RK45 ODE integration.
- **Model-free splines and LOWESS:** Natural cubic splines (de Boor 1978), Akima subsplines (Akima 1970), Reinsch smoothing splines (Reinsch 1967; Hutchinson & de Hoog 1985), and Cleveland LOWESS (Cleveland 1979). See [Fit Spline / LOWESS Curve](analyses/xy-regression.md#analysis-fit-spline-lowess).
