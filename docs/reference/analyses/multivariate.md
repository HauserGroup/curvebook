# Multivariate, GLM & covariance models

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Generalized linear models (Gaussian, logistic, Poisson, Negative Binomial), PCA/PCR, correlation matrices, hierarchical and k-means clustering, MICE multiple imputation, ANCOVA, and MANOVA — matching the **Multivariate** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Generalized linear models (linear, logistic, Poisson, Negative Binomial) {#analysis-generalized-linear-model}

### Overview & when to use

Use this analysis to model a continuous, binary, or count outcome as a function of multiple continuous and categorical predictors. Open it from **Analyze › Analyze…** under **Multivariate**. It works with **Multiple Variables**, **XY**, and **Column** tables.

CurveBook supports the Gaussian (identity link), binomial/logistic (logit link), Poisson (log link), and Negative Binomial NB2 (log link) families:

- **Predictors and formulas:** Categorical predictors are dummy-coded with customizable reference levels. Optional model formulas add two- and three-way interactions, polynomial terms (`X^2`, `X^3`), and transformed terms (`sqrt(X)`, `ln(X)`).
- **Weighting and dispersion:** Linear models support unweighted, analytical-scheme, or explicit-column weighted least squares. Poisson models support canonical, quasi-Poisson, or HC1 robust-sandwich dispersion.
- **Model comparison and intervals:** Compare a full model against a reduced nested model by an extra-sum-of-squares *F* test (linear) or deviance likelihood-ratio test (logistic and Poisson) alongside $\Delta\text{AIC}_c$. Confidence intervals use Wald or profile-likelihood bounds.

### Reported outputs & interpretation

- **Gaussian (linear):** **Summary**, **Parameters and CIs**, and **Diagnostics** report coefficient estimates, SEs, *t*, *P*, *t*-based CIs, VIF, Type III partial SS/*F*/*P*, $R^2$, adjusted $R^2$, $S_{y.x}$, omnibus *F* and *P*, AIC, $\text{AIC}_c$, BIC, Durbin–Watson statistic, parameter correlation matrix, studentized residuals, leverage, Cook's $D$, and DFBETAs. Rows with blank $Y$ receive predictions with confidence and prediction intervals automatically.
- **Logistic:** Log-odds coefficients with SE, Wald $z$ and *P*, odds ratios $\exp(\hat{\beta}_j)$ with delta-method SEs and Wald or profile-likelihood CIs, likelihood-ratio $\chi^2$ and *P*, McFadden/Nagelkerke/Tjur pseudo-$R^2$, AIC, $\text{AIC}_c$, BIC, Hosmer–Lemeshow calibration test and bins, ROC curve and AUC, parameter correlation matrix, influence diagnostics, predicted probabilities for new rows, and a classification table at the chosen cutoff (default `0.5`).
- **Poisson:** Log-rate coefficients and incidence rate ratios $\exp(\hat{\beta}_j)$ with SEs and CIs, residual deviance, Pearson dispersion $\chi^2 / \text{df}$, likelihood-ratio $\chi^2$ and *P*, McFadden pseudo-$R^2$, AIC/$\text{AIC}_c$/BIC, correlation matrix, influence and deviance diagnostics, and out-of-sample rate predictions. Under quasi-Poisson dispersion, SEs scale by $\sqrt{\hat{\phi}}$, term tests use Student-*t* ($\text{df} = n - p$), the omnibus test uses a dispersion-scaled deviance *F* test, and information criteria report QAIC, $\text{QAIC}_c$, and QBIC ($K = p + 1$). Under robust-sandwich dispersion, HC1 SEs are used and profile-likelihood CIs fall back to Wald.
- **Negative Binomial (NB2):** Log-rate coefficients and incidence rate ratios with profile-likelihood or Wald CIs, dispersion parameter $\theta$ and $\text{SE}(\theta)$, the Self & Liang (1987) boundary-mixture likelihood-ratio test against Poisson ($\frac{1}{2}\chi^2_0 + \frac{1}{2}\chi^2_1$), residual and conditional null deviances, Pearson $\chi^2 / \text{df}$, omnibus LR $\chi^2$ and *P*, McFadden pseudo-$R^2$, AIC and $\text{AIC}_c$, correlation matrix, Pearson and deviance residuals, influence diagnostics, and out-of-sample count predictions.

See [Analysis Registry: `generalized-linear-model`](../registry/tables.html#analysis-kind-generalized-linear-model) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Collinearity and residuals:** The checklist flags rank-deficient or aliased predictors detected by SVD, high multicollinearity ($\text{VIF} > 5$ and $\text{VIF} > 10$), and non-normal residuals in Gaussian models (Shapiro–Wilk).
- **Separation and overdispersion:** Logistic models detect Albert–Anderson separation and stop cleanly instead of returning diverging estimates. Poisson and NB2 models report overdispersion, convergence status, and the Poisson-vs-NB2 boundary test (including when $\theta \to \infty$ reaches the Poisson limit).
- **Outcome and sample-size limits:** Logistic models require binary $0/1$ outcomes. Poisson and NB2 models require non-negative integer counts, and quasi-Poisson dispersion applies only to Poisson models. Models require at least $n \ge p + 1$ complete rows (at least 3 rows on XY tables), at least 2 active levels per categorical predictor after dropping incomplete rows, and raw (not pre-summarized) subcolumns.

### Defaults {#glm-defaults}

| Setting | Default |
|---|---|
| Family & intercept | Gaussian linear (`family = linear`), intercept included (`include_intercept = true`) |
| Weighting & dispersion | Unweighted (`weights = none`), canonical dispersion (`dispersion_mode = canonical`) |
| Confidence intervals & diagnostics | Symmetric Wald CIs (`ci_method = wald`; prefer profile-likelihood `ci_method = profile_likelihood` for small-sample or asymmetric logistic, Poisson, and NB2 GLMs), `compute_vif = true`, `emit_influence_diagnostics = false` |
| Logistic classification cutoff | `0.5` |

### References & verification

- **References:** Golub (1965) & Björck (1967) QR/SVD; McCullagh & Nelder (1989); Albert & Anderson (1984); Hosmer & Lemeshow (1980); Lawless (1987), Venables & Ripley (2002), Hilbe (2011) & Self & Liang (1987) (NB2 GLM).
- **Verification:** Verified against NIST StRD Linear Least Squares benchmarks and R (`stats::lm`, `stats::glm`, `MASS::glm.nb`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `glm` (preferred), `linear_glm`, `multiple_linear`, `logistic_glm`, `multiple_logistic`, `poisson_glm`, `multiple_poisson`, `negbin_glm`, or `negative_binomial_glm`.
- **Key options:** `family` (`linear`, `logistic`, `poisson`, `negative_binomial`), `response_column`, `predictor_columns`, `reference_levels`, `formula`, `include_intercept` (default `true`), `nested_comparison`, `weights`, `dispersion_mode` (`canonical`, `quasi_poisson`, `robust_sandwich`), `ci_method` (Wald or profile-likelihood), `emit_influence_diagnostics`, `compute_vif` (default `true`), and `classification_cutoff` (default `0.5`).
- **Full wire schema:** See [Analysis Registry: `generalized-linear-model`](../registry/tables.html#analysis-kind-generalized-linear-model) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Multivariate analysis (PCA, PCR, correlation, clustering, MICE) {#analysis-multivariate}

### Overview & when to use

Use this analysis for exploratory dimensionality reduction, pairwise correlation screening, hierarchical or $k$-means clustering, supervised principal component regression (PCR), or multiple imputation of missing data. Open it from **Analyze › Analyze…** under **Multivariate**. It works with **Multiple Variables**, **XY**, and **Column** tables.

- **PCA and PCR:** Standardize variables to decompose the correlation matrix, or leave unstandardized for the covariance matrix. Retain components by Kaiser's criterion ($\lambda > 1$), Horn's parallel analysis, a cumulative-variance threshold, or a fixed count. In the parameters dialog, the optional supervised **PCR Outcome Variable** selector is staged cleanly under **Advanced** (collapsed by default, showing a modified badge when an outcome is chosen).
- **Correlation matrix:** Computes Pearson $r$ (default), Spearman rank $\rho$, or tie-adjusted Kendall's $\tau_b$ (with tie-corrected normal-approximation *P* values) across all variable pairs, with Benjamini–Hochberg *q* values across off-diagonal pairs.
- **Clustering:** Supports hierarchical clustering of rows or columns (Euclidean, Manhattan, cosine, or Pearson-correlation dissimilarity; single, complete, average/UPGMA, weighted/WPGMA, centroid/UPGMC, median/WPGMC, or Ward D2 linkage) and $k$-means partitioning (`k-means++` initialization with Lloyd, Hartigan–Wong, or MacQueen algorithms). In the parameters dialog, specialist options—dendrogram **Cut height**, **Silhouette/Elbow Sweep Max K**, *k*-means partitioning algorithm (**Lloyd**, **Hartigan–Wong**, **MacQueen**), and the 17-index **Consensus optimal-K** suite (including the Tibshirani–Walther–Hastie gap statistic)—are staged under **Advanced** (collapsed by default, displaying a modified count when changed, and opening automatically if a field contains an invalid value).
- **Multiple imputation (MICE):** Imputes missing values by multivariate imputation by chained equations with predictive mean matching ($2$ to $50$ imputations) and pools estimates using Rubin's rules with Barnard–Rubin degrees of freedom.

### Reported outputs & interpretation

- **PCA and PCR:** **Summary** (eigenvalues; PCR $R^2$, adjusted $R^2$, *F*, RMSE, AIC/BIC), **Parameters and CIs** (loadings, predictor and component estimates), score and biplot coordinates, and **Diagnostics** (leverage and Cook's $D$).
- **Correlation matrix:** Symmetric matrices of correlation coefficients, unadjusted *P* values, Benjamini–Hochberg *q* values, and pairwise sample counts $n_{ij}$ (confidence intervals for individual correlation coefficients are not reported in the matrix summary).
- **Clustering:** **Summary** and **Parameters and CIs** (cluster centroids, assignments, within-cluster sum of squares, mean silhouette), **Diagnostics** (linkage merge schedule, cut silhouettes, cophenetic $r$, gap statistic), and **Covariance Matrix** (full distance and cophenetic matrices for smaller tables).
- **Multiple imputation:** Pooled means and optional pooled OLS regression coefficients with pooled SE, *t*, *P*, Barnard–Rubin CIs, and fraction of missing information (FMI).

See [Analysis Registry: `multivariate`](../registry/tables.html#analysis-kind-multivariate) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Missing data handling:** Correlation matrices use pairwise complete cases; pairs with $n < 3$ or zero variance are omitted from the Benjamini–Hochberg family. PCA and clustering require complete finite rows, while MICE imputes missing cells across incomplete rows.
- **Raw data required:** Pre-summarized subcolumns are rejected.
- **Checklist notes:** Reports retained component counts, cluster separation quality (mean silhouette $\ge 0.25$), MICE convergence, and when full distance matrices are omitted on large tables (the linkage tree and cophenetic $r$ are always kept).

### Defaults {#multivariate-defaults}

| Method | Setting | Default |
|---|---|---|
| **PCA / PCR** | Scaling, retention & PCR | Standardized correlation matrix (`standardize = true`), Kaiser/parallel retention rule, Horn parallel analysis off, supervised PCR outcome unset (staged under **Advanced**), `emit_extra_matrices = false` |
| **Correlation Matrix** | Coefficient & multiplicity | **Pearson *r*** (`method = pearson`), Benjamini–Hochberg *q* values across off-diagonal pairs |
| **Clustering** | Distance, linkage & direction | **Euclidean** distance (`euclidean`), **Ward** linkage (`ward_d2`), cluster **Rows** (`cluster_direction = rows`), automatic *k*-means cluster count (`k_means_k` unset) |
| **Clustering (Advanced)** | Specialist controls | `cut_height` and `k_sweep_max` unset (stepper starts at `6` when stepped), **Lloyd** *k*-means (`kmeans_algorithm = lloyd`), `consensus_optimal_k = false`, `emit_anova_tab = false` |
| **MICE** | Imputations & iterations | Configurable `imputations_m` (`2..=50`), `max_iters` (`1..=100`), deterministic seed |

### References & verification

- **References:** Hotelling (1933) & Jolliffe (2002); Horn (1965); Pearson (1896); Fisher (1921); Spearman (1904); Kendall (1938, 1945); Lloyd (1982); Arthur & Vassilvitskii (2007); Rousseeuw (1987); Lance & Williams (1967); Ward (1963); Murtagh & Legendre (2014); Hartigan & Wong (1979); MacQueen (1967); Charrad et al. (2014); Tibshirani, Walther & Hastie (2001); Caliński & Harabasz (1974); Davies & Bouldin (1979); Dunn (1974); Hubert & Levin (1976); McClain & Rao (1975); Milligan (1981); Ratkowsky & Lance (1978); Friedman & Rubin (1967); Marriott (1971); Ball & Hall (1965); Hartigan (1975); Krzanowski & Lai (1988); Frey & van Groenewoud (1972); Rubin (1987); Barnard & Rubin (1999); van Buuren & Groothuis-Oudshoorn (2011).
- **Verification:** Verified against R (`prcomp`, `hclust`, `kmeans`, `cluster::clusGap`, `cluster::silhouette`, `manova`, `cor`, and Rubin pooling) and exact analytical benchmarks for Dunn, C-index, McClain–Rao, Caliński–Harabasz, and Davies–Bouldin indices; composite indices (Hartigan, Krzanowski–Lai, Frey) are derived from these verified quantities ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `pca` (preferred), `principal_components`, `correlation`, `correlation_matrix`, `kendall`, `kendall_tau_b`, `kendall_correlation`, `clustering`, `kmeans`, `multiple_imputation`, `stats.multiple_imputation`, or `mice`.
- **PCA / PCR options:** `standardize`, `retention_rule`, `parallel_analysis_seed`, `pcr_outcome_column`.
- **Correlation options:** `method` (`pearson`, `spearman`, `kendall_tau_b` / `kendall`; legacy `spearman_rank` boolean still accepted).
- **Clustering options:** `distance` (`euclidean`, `manhattan`, `cosine`, `pearson_correlation_dissimilarity`), `linkage` (`single`, `complete`, `average`, `weighted`, `centroid`, `median`, `ward_d2`), `cluster_direction`, `cut_height`, `emit_anova_tab`, `k_means_k` ($\ge 2$), `kmeans_algorithm` (`lloyd`, `hartigan_wong`, `macqueen`), `k_sweep_max`, `consensus_optimal_k`.
- **MICE options:** `imputations_m` (`2..=50`), `max_iters` (`1..=100`), `seed`, `response_column`, `predictor_columns`.
- **Full wire schema:** See [Analysis Registry: `multivariate`](../registry/tables.html#analysis-kind-multivariate) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Analysis of covariance (ANCOVA) {#analysis-ancova}

### Overview & when to use

Use one-way / *k*-group ANCOVA to compare group means on a continuous outcome while linearly adjusting for one or more continuous covariates. Open it from **Analyze › Analyze…** under **Multivariate**.

It works with **Multiple Variables** tables (response, categorical grouping factor, and one or more covariate columns) and **XY** tables (treating *X* as the covariate and each *Y* dataset as a group). Choose Type III (marginal, default for unbalanced designs) or Type I (sequential, covariates entered first) sums of squares, an optional group-by-covariate interaction test for homogeneity of regression slopes, partial $\eta^2_p$ and $\omega^2_p$ effect sizes, and covariate-adjusted pairwise contrasts using the multiplicity methods in [Statistical analyses reference](../analyses.md).

### Reported outputs & interpretation

- **ANCOVA Table:** Group, covariate, residual, and total SS, df, MS, *F*, *P*, partial $\eta^2$, partial $\omega^2$, model $R^2$, and adjusted $R^2$.
- **Adjusted Group Means:** Unadjusted mean, grand-mean-centered adjusted mean (estimated marginal mean, EMM), SE, and confidence interval for each group.
- **Covariate Slopes:** Common slope estimate, SE, *t*, *P*, and confidence interval for each covariate.
- **Homogeneity of Slopes:** Omnibus (and per-covariate, when $q > 1$) extra-sum-of-squares *F* test comparing the separate-slope interaction model ($Y \sim \text{Group} + \mathbf{X} + \text{Group}:\mathbf{X}$) against the common-slope additive model.
- **Multiple Comparisons:** Covariate-adjusted pairwise contrasts using exact covariance $\text{SE}(\hat{\mu}_a^* - \hat{\mu}_b^*) = \sqrt{\text{MS}_{\text{error}} (\mathbf{c}^\top (Z^\top Z)^{-1} \mathbf{c})}$, with adjusted *P*/*q* values and CIs (where defined).
- **Residuals:** Observed *Y*, additive fitted $\hat{Y}$, and residual values for diagnostic plotting.

See [Analysis Registry: `ancova`](../registry/tables.html#analysis-kind-ancova) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Warns when the homogeneity-of-slopes interaction test shows evidence of non-parallel slopes ($P < \alpha$), reports Shapiro–Wilk normality of residuals, and lists omitted incomplete rows.
- **Design and sample-size requirements:** Requires at least 2 non-empty groups, at least 1 continuous covariate, a full-rank additive design matrix, and residual degrees of freedom $n - k - q \ge 1$. Collinear covariates or zero residual df return a structured error.
- **Raw observations required:** Pre-summarized XY subcolumns are rejected.

### Defaults {#ancova-defaults}

| Setting | Default |
|---|---|
| Sums of squares | Type III marginal (`ss_type = type_iii`) |
| Slope homogeneity & effect sizes | `test_homogeneity_of_slopes = true`, `compute_effect_sizes = true` |
| Post-hoc comparisons | **None** (threshold `0.05` when enabled) |

### References & verification

- **References:** Maxwell & Delaney (2004); Kutner, Nachtsheim, Neter, & Li (2005); Searle, Speed, & Milliken (1980).
- **Verification:** Verified against R (`lm`, `drop1`, `anova`, `predict`, `p.adjust`) across unbalanced one- and two-covariate designs ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `ancova` (preferred), `general_ancova`, `one_way_ancova`, `analysis_of_covariance`, or `stats.ancova`.
- **Key options:** `response_column`, `group_column`, `covariate_columns` (0-based Multiple Variables indices), `ss_type` (`type_iii` default, `type_i`), `test_homogeneity_of_slopes` (default `true`), `compute_effect_sizes` (default `true`), `multiplicity` (see [Statistical analyses reference](../analyses.md)), `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`.
- **Full wire schema:** See [Analysis Registry: `ancova`](../registry/tables.html#analysis-kind-ancova) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## One-way MANOVA {#analysis-manova}

### Overview & when to use

Use one-way multivariate analysis of variance (MANOVA) to test whether the vector of means across $p \ge 2$ continuous response variables differs across $g \ge 2$ independent groups in a single joint test. Open it from **Analyze › Analyze…** under **Multivariate**. It works with **Multiple Variables** tables.

MANOVA decomposes total multivariate variation into the between-group Hypothesis sums-of-squares-and-cross-products (SSCP) matrix $H$ and within-group Error SSCP matrix $E$, computes the eigenvalues $\lambda_1 \ge \dots \ge \lambda_s \ge 0$ of $E^{-1} H$ where $s = \min(p, g - 1)$, and reports all four classical multivariate test criteria alongside follow-up univariate one-way ANOVA *F* tests.

### Reported outputs & interpretation

- **Multivariate Tests:** Pillai's trace $V = \sum_{i=1}^{s} \lambda_i / (1 + \lambda_i)$, Wilks' $\Lambda = \prod_{i=1}^{s} (1 + \lambda_i)^{-1}$ with Rao's *F* approximation (exact whenever $s \le 2$), Hotelling–Lawley trace $U = \sum_{i=1}^{s} \lambda_i$, and Roy's largest root $\lambda_1$ (upper bound on *F* for $s > 1$), each with approximate or exact *F*, numerator and denominator df, and *P* value.
- **Univariate ANOVAs:** Per-response between-group and within-group SS, df, MS, *F*, *P* value, and $\eta^2$.
- **Hypothesis SSCP Matrix (H)**, **Error SSCP Matrix (E)**, and **Group Mean Vectors.**

See [Analysis Registry: `manova`](../registry/tables.html#analysis-kind-manova) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Missing rows and sample size:** Incomplete or excluded rows are dropped listwise, and retained/omitted counts are reported. The checklist reports the Pillai's trace omnibus result and warns when total sample size is small relative to $g \times p$.
- **Rank and degrees-of-freedom limits:** Requires $g \ge 2$ groups, $p \ge 2$ response variables, and error degrees of freedom $\nu_e = N - g \ge p$ so $E$ is strictly positive definite. When $s > 1$ and $\nu_e \le p + 1$, Hotelling–Lawley's *F* approximation is undefined and its *F*, denominator df, and *P* cells are left blank.
- **Collinearity:** Perfectly collinear responses or zero within-group error variance return a zero-variance error instead of `NaN`.

### Defaults {#manova-defaults}

| Setting | Default |
|---|---|
| Grouping & response columns | Auto-selected when omitted (first categorical column for `group_column`; all remaining numeric/calculated columns for `response_columns`) |
| Reported criteria | All four classical criteria (Pillai's trace, Wilks' $\Lambda$, Hotelling–Lawley trace, Roy's largest root) plus univariate follow-up ANOVAs |

### References & verification

- **References:** Wilks (1932); Rao (1951); Pillai (1955); Rencher (2002) *Methods of Multivariate Analysis* (2nd ed., Ch. 6).
- **Verification:** Verified against R (`manova` and `summary.aov`) across Pillai, Wilks, Hotelling–Lawley, Roy, and univariate follow-up oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `manova` (preferred), `one_way_manova`, or `stats.manova`.
- **Key options:** `group_column` (optional 0-based index; defaults to the first categorical column) and `response_columns` (optional list of two or more 0-based numeric indices; defaults to all numeric/calculated columns other than `group_column`).
- **Full wire schema:** See [Analysis Registry: `manova`](../registry/tables.html#analysis-kind-manova) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
