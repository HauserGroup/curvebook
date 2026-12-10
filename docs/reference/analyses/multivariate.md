# Multivariate, GLM & covariance models

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Generalized linear models (Gaussian, logistic, Poisson, Negative Binomial), PCA/PCR, correlation matrices, hierarchical and k-means clustering, MICE multiple imputation, ANCOVA, and MANOVA — matching the **Multivariate** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Generalized linear models (linear, logistic, Poisson, Negative Binomial) {#analysis-generalized-linear-model}

This analysis fits multivariable generalized linear models from four families: Gaussian with identity link (`linear`), binomial with logit link (`logistic`), Poisson with log link (`poisson`), and Negative Binomial NB2 with log link (`negative_binomial`). Categorical predictors are dummy-coded. The analysis can also report VIF collinearity diagnostics, residuals, and goodness-of-fit statistics. It works with Multiple Variables, XY, and Column tables (see [Analysis Registry: `generalized-linear-model`](../registry/tables.html#analysis-kind-generalized-linear-model)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `glm` (the preferred name), `linear_glm`, `multiple_linear`, `logistic_glm`, `multiple_logistic`, `poisson_glm`, `multiple_poisson`, `negbin_glm`, or `negative_binomial_glm`.
- **Options and defaults:**
  - `family`: `linear` (default), `logistic`, `poisson`, or `negative_binomial`.
  - `response_column`: 0-based index of the dependent variable.
  - `predictor_columns`: ordered list of the indices of covariates and categorical predictors.
  - `reference_levels`: list of `(categorical_col_idx, reference_level_label)` pairs that override the reference level used in treatment coding.
  - `formula`: optional two- and three-way interactions, polynomial terms (`X^2`, `X^3`), and transformed terms (`sqrt(X)`, `ln(X)`). `include_intercept` defaults to `true`.
  - `nested_comparison`: an optional formula for a reduced model. CurveBook compares it with the full model by an extra-sum-of-squares *F* test (linear) or a deviance likelihood-ratio test (logistic and Poisson), and by $\Delta\text{AIC}_c$.
  - Weighting, covariance, and diagnostics:
    - `weights`: `None` (default), an analytical `Scheme`, or an explicit `Column` index for weighted least squares in linear models.
    - `dispersion_mode`: `canonical` (default), `quasi_poisson`, or `robust_sandwich`.
    - `ci_method`: Wald or profile-likelihood CIs.
    - `emit_influence_diagnostics` (leverage, Cook's $D$, DFBETAs), `compute_vif` (default `true` for multivariable models), and `classification_cutoff` (the probability cutoff for logistic models, default `0.5`).
- **Reported outputs:**
  - `linear`:
    - Across **Summary**, **Parameters and CIs**, and **Diagnostics**: coefficient estimates, SEs, *t*, *P*, `conf%` *t*-based CIs, VIF, and Type III partial SS, *F*, and *P*.
    - Fit statistics: $R^2$, adjusted $R^2$, $S_{y.x}$, the omnibus *F* and *P*, AIC, AICc, BIC, the Durbin–Watson statistic, and the parameter correlation matrix (`glm-linear-correlation`).
    - Studentized residuals, leverage, Cook's distance, and DFBETAs (`glm-linear-diagnostics`).
    - Predictions with CIs and PIs, computed automatically for rows whose $Y$ is blank.
  - `logistic`:
    - Log-odds coefficients $\hat{\beta}_j$, SE, Wald $z$ and $P$, and odds ratios $\exp(\hat{\beta}_j)$ with delta-method SEs and Wald or profile-likelihood CIs.
    - Fit statistics: the likelihood-ratio $\chi^2$ and $P$, McFadden, Nagelkerke, and Tjur pseudo-$R^2$, AIC, AICc, BIC, and the Hosmer–Lemeshow $\chi^2$, *P*, and calibration bins (`glm-logistic-calibration`).
    - The ROC curve (`glm-logistic-roc`) and AUC, the parameter correlation matrix (`glm-logistic-correlation`), influence diagnostics (`glm-logistic-diagnostics`), predicted probabilities for new rows, and a classification table at `classification_cutoff`.
  - `poisson`:
    - Log-rate coefficients $\hat{\beta}_j$, SE, Wald $z$ and $P$, and incidence rate ratios $\exp(\hat{\beta}_j)$ with delta-method SEs and Wald or profile-likelihood CIs. Under `quasi_poisson`, SEs scale by $\sqrt{\hat{\phi}}$ and term tests switch from normal $z$ to Student-$t$ ($\text{df} = n - p$); under `robust_sandwich`, HC1 sandwich SEs are used and profile-likelihood CIs fall back to Wald.
    - Fit statistics: residual deviance, the Pearson dispersion $\chi^2 / \text{df}$, the likelihood-ratio $\chi^2$ and $P$ (or dispersion-scaled deviance *F* test under `quasi_poisson`), McFadden pseudo-$R^2$, and AIC, AICc, and BIC (reported as QAIC, QAICc, and QBIC with $K = p + 1$ under `quasi_poisson`).
    - The parameter correlation matrix (`glm-poisson-correlation`), influence and deviance diagnostics (`glm-poisson-diagnostics`), and predicted rates for new rows.
  - `negative_binomial`:
    - Log-rate coefficients $\hat{\beta}_j$, SE, Wald $z$ and $P$, and incidence rate ratios $\exp(\hat{\beta}_j)$ with delta-method SEs and profile-likelihood or Wald CIs, plus the NB2 dispersion parameter $\theta$ (`Dispersion (theta)`), $\text{SE}(\theta)$, and the boundary-mixture likelihood-ratio test against Poisson ($\frac{1}{2}\chi^2_0 + \frac{1}{2}\chi^2_1$; Self & Liang 1987) (`glm-negbin-params`, `glm-negbin-ratios`).
    - Fit statistics: residual deviance, conditional null deviance at the full-model $\theta$, Pearson $\chi^2 / \text{df}$ dispersion, omnibus LR $\chi^2$ and *P* against a freely fitted intercept-only NB2 model, McFadden pseudo-$R^2$, AIC, and $\text{AIC}_c$.
    - The parameter correlation matrix (`glm-negbin-correlation`), Pearson and deviance residuals (`glm-negbin-residuals`), influence diagnostics (`glm-negbin-diagnostics`), and out-of-sample count predictions (`glm-oos-predictions`).
- **Diagnostic checks:** The checklist flags rank-deficient or aliased (collinear) columns found by SVD, high multicollinearity (`VIF > 5` and `VIF > 10`), and non-normal residuals in Gaussian models (Shapiro–Wilk). It also reports Albert–Anderson separation during logistic IRLS, overdispersion or convergence problems in Poisson models, the Poisson-vs-NB2 overdispersion boundary LRT (including when $\theta \to \infty$ reaches the Poisson limit), and rows omitted because they were incomplete.
- **Edge cases and limits:**
  - `logistic` fails if an outcome is not 0 or 1; `poisson` and `negative_binomial` fail if an outcome is negative or not a non-negative integer count (and `quasi_poisson` dispersion mode is restricted to `poisson`).
  - If a categorical predictor has fewer than 2 levels left after incomplete rows are removed, the analysis raises a zero-variance error.
  - The model needs at least $n \ge p + 1$ complete rows (and at least 3 rows on XY tables). Pre-summarized subcolumns are rejected. Under separation, the fit stops and reports it instead of returning diverging estimates.
- **References and verification:**
  - References: Golub (1965) & Björck (1967) QR/SVD; McCullagh & Nelder (1989); Albert & Anderson (1984); Hosmer & Lemeshow (1980); Lawless (1987), Venables & Ripley (2002), Hilbe (2011) & Self & Liang (1987) (NB2 GLM).
  - Verified against: NIST StRD Linear Least Squares and `R 4.6.1` (`stats::lm`, `stats::glm`, `MASS::glm.nb`) ([verification overview](../../evidence/overview.md)).

---

## Multivariate analysis (PCA, PCR, correlation, clustering, MICE) {#analysis-multivariate}

This analysis groups several multivariate methods: exploratory principal component analysis (PCA), correlation matrices, clustering, supervised principal component regression (PCR), and multiple imputation. It works with Multiple Variables, XY, and Column tables (see [Analysis Registry: `multivariate`](../registry/tables.html#analysis-kind-multivariate)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `pca` (the preferred name), `principal_components`, `correlation`, `correlation_matrix`, `kendall`, `kendall_tau_b`, `kendall_correlation`, `clustering`, `kmeans`, `multiple_imputation`, `stats.multiple_imputation`, or `mice`.
- **Options and defaults:**
  - PCA and PCR:
    - `standardize`: `true` for PCA on the correlation matrix, `false` for PCA on the covariance matrix.
    - `retention_rule`: the Kaiser criterion ($\lambda > 1$), Horn (1965) parallel analysis (seeded by `parallel_analysis_seed`), a cumulative-variance threshold, or a fixed number of components.
    - Provide `pcr_outcome_column` to run supervised PCR.
  - Correlation matrix: `method` selects `pearson` (default; Pearson $r$), `spearman` (Spearman rank $\rho$), or `kendall_tau_b` (alias `kendall`; tie-adjusted Kendall's $\tau_b$ with tie-corrected normal-approximation *P* values). The legacy boolean `spearman_rank` remains supported for backward compatibility.
  - Clustering:
    - `distance`: `euclidean`, `manhattan`, `cosine`, or `pearson_correlation_dissimilarity`.
    - `linkage`: `single`, `complete`, `average` (UPGMA), `weighted` (WPGMA), `centroid` (UPGMC), `median` (WPGMC), or `ward_d2` (the Murtagh–Legendre Ward criterion).
    - `cluster_direction` (rows or columns), `cut_height`, and `emit_anova_tab`.
    - For partitioning, set `k_means_k` ($k \ge 2$, initialized with `k-means++`) and `kmeans_algorithm` (`lloyd`, `hartigan_wong`, or `macqueen`).
    - `k_sweep_max` and `consensus_optimal_k` choose $k$ by majority consensus over 17 indices, in the style of NbClust, and by the Tibshirani–Walther–Hastie gap statistic (`gap-statistic`).
  - Multiple imputation: `imputations_m` (2 to 50), `max_iters` (1 to 100), `seed`, `response_column`, and `predictor_columns`. CurveBook imputes by MICE with predictive mean matching and pools the estimates using Rubin's (1987) rules with Barnard–Rubin (1999) degrees of freedom.
- **Reported outputs:**
  - PCA and PCR: **Summary** (`pca-eigenvalues`; `pcr-summary` with $R^2$, adjusted $R^2$, *F*, RMSE, and AIC/BIC), **Parameters and CIs** (`pca-loadings`, `pcr-predictors`, `pcr-components`), score and biplot coordinates, and **Diagnostics** (`pcr-diagnostics`, with leverage and Cook's $D$).
  - Correlation matrix: symmetric matrices of $r$, unadjusted *P* values, Benjamini–Hochberg *q* values adjusted across the off-diagonal pairs, and the pairwise sample counts $n_{ij}$.
  - Clustering: **Summary** and **Parameters and CIs** report cluster centroids, cluster assignments, the within-cluster sum of squares (WCSS), and the mean silhouette. **Diagnostics** reports the linkage merge schedule, the silhouettes at each cut, and the cophenetic $r$. **Covariance Matrix** holds the full distance and cophenetic matrices when $n$ is small enough to display.
  - Multiple imputation: pooled means and, optionally, pooled OLS coefficients with pooled SE, *t*, *P*, `conf%` Barnard–Rubin CIs, and the fraction of missing information (FMI).
- **Diagnostic checks:** The checklist notes when the full matrices are omitted for a large clustering table (the cophenetic $r$ and the linkage tree are kept). It also reports cluster separation quality (`silhouette >= 0.25`), how many components the Kaiser or parallel-analysis rule retained, and whether the imputation converged.
- **Edge cases and limits:** Correlation matrices use pairwise complete cases. A pair with $n < 3$ or zero variance gets `NaN` and is left out of the Benjamini–Hochberg family. PCA and clustering require complete, finite cases; MICE imputes missing cells across incomplete rows. All three reject pre-summarized subcolumns.
- **References and verification:**
  - References: Hotelling (1933) & Jolliffe (2002); Horn (1965); Pearson (1896); Fisher (1921); Spearman (1904); Kendall (1938, 1945); Lloyd (1982); Arthur & Vassilvitskii (2007); Rousseeuw (1987); Lance & Williams (1967); Ward (1963); Murtagh & Legendre (2014); Hartigan & Wong (1979); MacQueen (1967); Charrad et al. (2014); Tibshirani, Walther & Hastie (2001); Caliński & Harabasz (1974); Davies & Bouldin (1979); Dunn (1974); Hubert & Levin (1976); McClain & Rao (1975); Milligan (1981); Ratkowsky & Lance (1978); Friedman & Rubin (1967); Marriott (1971); Ball & Hall (1965); Hartigan (1975); Krzanowski & Lai (1988); Frey & van Groenewoud (1972); Rubin (1987); Barnard & Rubin (1999); van Buuren & Groothuis-Oudshoorn (2011).
  - Verified against: `R 4.6.1` (`prcomp`, `hclust`, `kmeans`, `cluster::clusGap` for the gap statistic's observed $\log W_k$, and `pt`/`qt` for Rubin pooling) ([verification overview](../../evidence/overview.md)).
  - Cluster-validity indices: Rubin, Friedman, Marriott, trace $W$, Ball–Hall, Calinski–Harabasz, and Ratkowsky–Lance are checked against `R 4.6.1` `manova` on Fisher's iris data (Wilks' $\Lambda$, the Hotelling–Lawley trace, and the within- and between-cluster sums-of-squares matrices); the point-biserial index against `cor`, and the silhouette against `cluster::silhouette`. Dunn, C-index, McClain–Rao, Calinski–Harabasz, and Davies–Bouldin are also checked against exact values derived by hand on small uneven point sets. Hartigan, Krzanowski–Lai, and Frey are combinations of these quantities and have no independent check of their own.

---

## Analysis of covariance (ANCOVA) {#analysis-ancova}

One-way / *k*-group analysis of covariance (ANCOVA) compares group means on a continuous outcome while linearly adjusting for one or more continuous covariates. It reports Type III (marginal) or Type I (sequential) sums of squares, grand-mean-centered adjusted group means (estimated marginal means, EMMs) with standard errors and confidence intervals, common covariate slopes, an optional group-by-covariate interaction *F*-test for homogeneity of regression slopes, partial $\eta^2$ and $\omega^2$ effect sizes, and optional covariate-adjusted pairwise group comparisons. It works with Multiple Variables tables (explicit response, categorical grouping factor, and one or more covariate columns) and XY tables (using *X* as the covariate and each *Y* dataset as a group) (see [Analysis Registry: `ancova`](../registry/tables.html#analysis-kind-ancova)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `ancova` (the preferred name), `general_ancova`, `one_way_ancova`, `analysis_of_covariance`, or `stats.ancova`.
- **Options and defaults:**
  - `response_column`, `group_column`, and `covariate_columns`: zero-based column indices on Multiple Variables tables.
  - `ss_type`: `type_iii` (default; marginal SS for unbalanced designs) or `type_i` (sequential SS with covariates entered prior to group).
  - `test_homogeneity_of_slopes`: boolean (default `true`). Fits the separate-slope interaction model ($Y \sim \text{Group} + \mathbf{X} + \text{Group}:\mathbf{X}$) and evaluates the omnibus (and per-covariate, when $q > 1$) extra-sum-of-squares *F*-test against the common-slope additive model.
  - `compute_effect_sizes`: boolean (default `true`). Reports partial $\eta^2$ and partial $\omega^2$ for the group factor and every covariate.
  - `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`: covariate-adjusted pairwise contrasts between estimated marginal means using exact covariance $\text{SE}(\hat{\mu}_a^* - \hat{\mu}_b^*) = \sqrt{\text{MS}_{\text{error}} (\mathbf{c}^\top (Z^\top Z)^{-1} \mathbf{c})}$.
- **Reported outputs:**
  - **ANCOVA Table** (`ancova-table`): group, covariate, residual, and total SS, df, MS, *F*, *P*, partial $\eta^2$, and partial $\omega^2$, plus model $R^2$ and adjusted $R^2$.
  - **Adjusted Group Means** (`ancova-adjusted-means`): unadjusted mean, grand-mean-centered adjusted mean (EMM), SE, and confidence interval for each group level.
  - **Covariate Slopes** (`ancova-covariate-slopes`): common slope estimate, SE, *t*, *P*, and confidence interval for each covariate.
  - **Homogeneity of Slopes** (`ancova-homogeneity`): omnibus and per-covariate group-by-covariate interaction *F*-tests.
  - **Multiple Comparisons** (`ancova-posthoc`): covariate-adjusted pairwise contrasts with multiplicity-adjusted *P*/*q* values and CIs (where defined).
  - **Residuals** (`ancova-residuals`): observed *Y*, additive fitted $\hat{Y}$, and residual values for diagnostic plotting.
- **Diagnostic checks:** The assumption checklist warns when the homogeneity-of-slopes interaction test is significant ($p < \alpha$), reports residual Shapiro–Wilk normality, and flags omitted incomplete rows.
- **Edge cases and limits:** Requires at least two non-empty groups, at least one continuous covariate, full rank of the additive design matrix, and residual degrees of freedom $n - k - q \ge 1$. Collinear covariates or zero residual degrees of freedom return a structured error rather than invalid estimates. Pre-summarized XY subcolumns are rejected because ANCOVA requires raw observations.
- **References and verification:**
  - References: Maxwell & Delaney (2004); Kutner, Nachtsheim, Neter, & Li (2005); Searle, Speed, & Milliken (1980).
  - Verified against: `R 4.6.1` (`lm`, `drop1(..., test = "F")`, `anova`, `predict(..., se.fit = TRUE)`, `p.adjust`) for unbalanced 1-covariate and 2-covariate designs ([verification overview](../../evidence/overview.md)).

---

## One-way MANOVA {#analysis-manova}

One-way multivariate analysis of variance (MANOVA) tests whether the vector of means across $p \ge 2$ continuous response variables differs across $g \ge 2$ independent groups in a single joint test. It decomposes total multivariate variation into the between-group Hypothesis sums-of-squares-and-cross-products (SSCP) matrix $H$ and the within-group Error SSCP matrix $E$, computes the eigenvalues $\lambda_1 \ge \dots \ge \lambda_s \ge 0$ of $E^{-1} H$ where $s = \min(p, g - 1)$, and reports all four classical multivariate test criteria alongside follow-up univariate one-way ANOVA $F$ tests. It works with Multiple Variables tables (see [Analysis Registry: `manova`](../registry/tables.html#analysis-kind-manova)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `manova` (the preferred name), `one_way_manova`, or `stats.manova`.
- **Options and defaults:**
  - `group_column`: optional zero-based column index of the categorical grouping variable; when omitted, CurveBook selects the first categorical variable column.
  - `response_columns`: optional list of two or more zero-based numeric response column indices; when empty, CurveBook includes every continuous/calculated column other than `group_column`.
- **Reported outputs:**
  - **Multivariate Tests** (`manova-multivariate`): **Pillai's trace** $V = \sum_{i=1}^{s} \lambda_i / (1 + \lambda_i)$, **Wilks' $\Lambda$** $= \prod_{i=1}^{s} (1 + \lambda_i)^{-1}$ with Rao's $F$ approximation (exact whenever $s \le 2$), **Hotelling–Lawley trace** $U = \sum_{i=1}^{s} \lambda_i$, and **Roy's largest root** $\lambda_1$ (upper bound on $F$ for $s > 1$), each with approximate or exact $F$, numerator and denominator degrees of freedom, and $P$ value.
  - **Univariate ANOVAs** (`manova-univariate`): per-response between-group and within-group SS, df, and MS, alongside $F$, $P$ value, and $\eta^2$.
  - **Hypothesis SSCP Matrix (H)** (`manova-sscp-h`), **Error SSCP Matrix (E)** (`manova-sscp-e`), and **Group Mean Vectors** (`manova-group-means`).
  - **Scalars:** `Pillai's trace`, `Pillai F`, `Pillai num df`, `Pillai den df`, `Pillai P`, `Wilks' Lambda`, `Wilks F`, `Wilks num df`, `Wilks den df`, `Wilks P`, `Hotelling-Lawley trace`, `Hotelling-Lawley F`, `Hotelling-Lawley num df`, `Hotelling-Lawley den df`, `Hotelling-Lawley P`, `Roy's largest root`, `Roy F`, `Roy num df`, `Roy den df`, `Roy P`, `Observations`, `Groups`, `Response variables`, `Hypothesis df`, `Error df`, and per-response `Univariate F` and `Univariate P`.
- **Diagnostic checks:** Complete-case listwise row alignment drops incomplete or excluded rows and reports the retained and omitted counts. The checklist notes the Pillai's trace omnibus decision and warns when total sample size is small relative to $g \times p$.
- **Edge cases and limits:**
  - Requires at least $g \ge 2$ groups, $p \ge 2$ response columns, and error degrees of freedom $\nu_e = N - g \ge p$ so that $E$ is strictly positive definite. When $s > 1$ and $\nu_e \le p + 1$, Hotelling–Lawley's $F$ approximation is undefined, so its `Approx. F`, `Den df`, and `P value` cells are left blank and the corresponding scalars are omitted.
  - Perfectly collinear responses or zero within-group error variance produce a clear zero-variance error instead of `NaN`.
- **References and verification:**
  - References: Wilks (1932); Rao (1951); Pillai (1955); Rencher (2002) *Methods of Multivariate Analysis* (2nd ed., Ch. 6).
  - Verified against: `R 4.6.1` `summary(manova(Y ~ g), test = ...)` across Pillai, Wilks, Hotelling–Lawley, Roy, and univariate `summary.aov` oracles ([verification overview](../../evidence/overview.md)).
