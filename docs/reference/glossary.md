# Glossary

<!-- Audience: Tier 2 Technical Reference (reference) — concise technical definitions of CurveBook statistical, numerical, graphing, and software terms belong here; link to Tier 1 guides (get-started.md or desktop-gui.md) for scientist walkthroughs. -->

This glossary defines the statistical, numerical, graphing, and software terms used throughout CurveBook's reference manual. If you are new to CurveBook, start with [Install CurveBook](get-started.md) or [Your first curve fit](desktop-gui.md).

---

## A–C {#glossary-a-c}

- **$\text{AIC}_c$ (Corrected Akaike Information Criterion):** A bias-corrected model selection score, $\text{AIC}_c = N\ln(\text{SS}/N) + 2K_{\text{eff}} + \frac{2K_{\text{eff}}(K_{\text{eff}}+1)}{N - K_{\text{eff}} - 1}$, where $K_{\text{eff}} = K + 1$. CurveBook reports $\Delta\text{AIC}_c$, Akaike weights, and evidence ratios for both nested and non-nested models (Akaike 1974; Hurvich & Tsai 1989; Burnham & Anderson 2002).
- **Alpha ($\alpha$):** The pre-specified Type I error threshold, 0.05 by default for tests and power planning, corresponding to a confidence level of $(1 - \alpha) \times 100\%$.
- **ANCOVA line comparison:** In [linear regression](registry/tables.html#analysis-kind-linear-regression), *F*-tests comparing fitted slopes and elevations across two or more datasets. Both tests are always computed; when the equal-slopes *P* value is small, a parallel-slopes caveat accompanies the equal-elevations result.
- **Archetype (Table Type):** One of CurveBook's eight structural table types (**XY**, **Column**, **Grouped**, **Contingency**, **Survival**, **Parts of Whole**, **Multiple Variables**, and **Nested**). In the desktop app, the archetype and subcolumn layout are labeled **Table Type** and **Table Format**; together they determine eligible analyses and graph families.
- **AUC (Area Under Curve):** Either the trapezoidal integral under an $(X, Y)$ curve (Yeh & Kwan 1978) or the nonparametric area under an empirical [ROC curve](registry/tables.html#analysis-kind-roc-curve).
- **Barnard's exact test:** An unconditional exact test of association in a $2\times 2$ table that maximizes the hypergeometric or binomial *P* value over the nuisance probability $\pi \in (0, 1)$ (Barnard 1945).
- **Bayes factor ($\text{BF}_{10}$, $\text{BF}_{01}$, JZS):** The ratio of marginal likelihoods comparing the alternative hypothesis against the null ($\text{BF}_{10} = p(\text{data}\mid H_1)/p(\text{data}\mid H_0)$, with $\text{BF}_{01} = 1/\text{BF}_{10}$). For one-sample, paired, and pooled unpaired *t*-tests, CurveBook evaluates the default two-sided Jeffreys–Zellner–Siow (JZS) Bayes factor with a Cauchy prior of scale $r$ on standardized effect size $\delta$ (default $r = \sqrt{2}/2$), plus a robustness curve over $r \in [0.1, 2.0]$ (Rouder et al. 2009; Jeffreys 1961; Ly, Verhagen & Wagenmakers 2016).
- **Bland–Altman plot and limits of agreement:** A method-comparison plot of the difference $(A - B)$, or percentage difference, against the mean $(A + B)/2$, showing mean bias, its confidence interval, and the limits of agreement $\bar{d} \pm z_{1-\alpha/2}\text{SD}_d$ (Bland & Altman 1986, 1999).
- **Broken axis:** An axis split into 1 to 3 disjoint data ranges, each linear or nonlinear, separated by configurable gaps and break marks (double slash, zigzag, or blank gap).
- **Brown–Forsythe test:** A test of equal variances running a one-way ANOVA on absolute deviations from group medians (Brown & Forsythe 1974a), or the Brown–Forsythe $F^*$ test of group means under unequal variances (Brown & Forsythe 1974b).
- **Brunner–Munzel test:** A heteroscedastic nonparametric rank-based test of stochastic superiority $p = P(X < Y) + \frac{1}{2}P(X = Y)$ across two independent groups without assuming equal variances or identical distributions, paired with Neubert–Brunner permutation *P* values (Brunner & Munzel 2000; Neubert & Brunner 2007).
- **Calculated Variable:** A read-only derived column defined by an `=` formula on a Multiple Variables table, recomputed automatically using numeric, conditional, aggregate, and window functions ([Calculated Variables](tables.md#calculated-variables)).
- **Calibration (inverse interpolation):** Predicting an unknown $X$ from an observed $Y$ using a fitted line or curve. Linear fits use exact Fieller (1954) intervals; nonlinear fits use root finding with band intersections.
- **Checkpoint:** A full, validated snapshot of a project stored inside the `.curvebook` archive (**File › Checkpoints › Create Checkpoint…**). Checkpoints persist across sessions and stay separate from session undo/redo history.
- **Compact Letter Display (CLD):** Letter groupings (`a`, `ab`, `b`, …) shown above plotted groups to summarize all-pairwise comparisons, computed with Piepho's (2004) algorithm. Means sharing at least one letter are not significantly different by the named pairwise test at the stated $\alpha$ (Piepho 2018); differing letter sets that still share a letter (such as `ab` and `bc`) do not indicate a difference, and sharing a letter does not prove equality.
- **Concordance ($C$-index):** Harrell's discrimination statistic for Cox proportional hazards models, measuring the fraction of comparable subject pairs ordered consistently by predicted risk (Harrell et al. 1982).
- **CVD (Color-Vision Deficiency) preview:** A non-destructive on-screen simulation of color-vision deficiency (deuteranopia, protanopia, tritanopia, or grayscale) based on Machado (2009) matrices. Stored figure colors and exports stay unchanged.

---

## D–L {#glossary-d-l}

- **DAG (Directed Acyclic Graph):** The dependency graph linking data tables, `=` Calculated Variables, linked data regions, Info constants, results sheets, hooked parameters, graphs, and page layouts.
- **DeLong method:** A nonparametric U-statistic estimator for ROC AUC variance that supports comparing two AUCs from correlated or uncorrelated curves (DeLong, DeLong & Clarke-Pearson 1988).
- **Deming (Model II) regression:** Errors-in-variables linear regression for data with error in both $X$ and $Y$, minimizing residuals weighted by the error-variance ratio with leave-one-out jackknife SEs (Deming 1943; Linnet 1990).
- **Dependency (parameter collinearity):** An index of multi-parameter redundancy, $R_j^2$, measuring how strongly $\theta_j$ correlates with linear combinations of the other free parameters. Values above 0.9999 flag an ambiguous fit.
- **Diagnostics-only checklist:** Non-blocking diagnostic rows on results sheets reporting assumption checks, statuses, and methodological limits. CurveBook never recommends replacement tests or transforms your data automatically.
- **Embedded image:** A PNG, JPEG, or TIFF raster image (up to 32 MiB, 16,384 px per side, and 67,108,864 decoded pixels) placed on a graph or page layout with crop, rotation, aspect-lock, and border options.
- **Equalize-scale mode:** A page-layout setting (**Arrange › Equalize Scaling…**) that aligns the data-to-point ratios of inner plot areas across multi-panel graphs (matching the smallest plot, largest plot, or an explicit percentage) to within 0.25 pt.
- **Error code:** A stable machine-readable diagnostic identifier shared across the CLI, batch runner, and MCP server (such as `bad_input`, `path_escape`, or `unsupported_version`).
- **Exclusion:** A non-destructive cell mask omitting an observation from calculations and plotted curves while keeping the raw value intact alongside optional reason tags, notes, and UTC timestamps.
- **Extra-sum-of-squares *F*-test:** A variance-ratio *F*-test comparing a simpler nested model with a fuller model (Motulsky & Christopoulos 2004).
- **FDR (False Discovery Rate):** The expected proportion of false discoveries among rejected hypotheses, controlled in CurveBook via Benjamini–Hochberg (1995), two-stage Benjamini–Krieger–Yekutieli (2006), Benjamini–Yekutieli (2001), or ROUT outlier elimination.
- **Fit identifiability:** A post-fit diagnostic status (identifiable, ambiguous, or not assessed) flagging poorly determined parameters caused by extreme dependency, rank-deficient Jacobians, boundary hits, or high nonlinearity.
- **Frozen sheet:** A read-only lock (**Edit › Freeze Sheet**) preventing edits to a data table's values, dimensions, or subcolumn modes—or freezing a results sheet at its current snapshot—until unfrozen.
- **FWER (Family-Wise Error Rate):** The probability of making at least one Type I error across a family of tests, strongly controlled by Bonferroni, Holm, Šidák, Holm–Šidák, Tukey–Kramer, Dunnett, Games–Howell, and Dunn procedures (whereas Newman–Keuls and Fisher's unprotected LSD do not guarantee strong FWER control beyond three or two groups, respectively).
- **Greenhouse–Geisser $\hat{\varepsilon}$ / Huynh–Feldt $\tilde{\varepsilon}$:** Sphericity multipliers adjusting degrees of freedom in repeated-measures ANOVA when compound symmetry fails (Greenhouse & Geisser 1959; Huynh & Feldt 1976; Lecoutre 1991).
- **GLM (Generalized Linear Model):** Multivariable regression for linear, logistic, Poisson, and negative binomial count families, fitted by QR/SVD or IRLS (McCullagh & Nelder 1989; Lawless 1987).
- **Greenwood standard error:** The product-limit variance estimator for the Kaplan–Meier survival estimate $S(t)$, yielding linear or asymmetric complementary log-log ($\ln(-\ln S(t))$) confidence bounds (Greenwood 1926; Kalbfleisch & Prentice 2002).
- **Hedges' *g*:** A standardized mean difference with small-sample bias correction, $g = J(\text{df})\,d$, subscripted by standardiser ($g_s$ using pooled SD for unpaired groups; $g_z$ using SD of paired differences), paired with exact noncentral-*t* confidence intervals (Hedges 1981; Steiger 2004).
- **Hodges–Lehmann shift estimator:** A nonparametric shift estimate—the median of pairwise differences $x_i - y_j$ (Mann–Whitney) or Walsh averages $(d_i + d_j)/2$ (Wilcoxon signed-rank, which assumes symmetric paired differences and differs in general from the sample median of paired differences)—paired with exact order-statistic confidence intervals (Hodges & Lehmann 1963; Monahan 1984).
- **Hook source:** A reactive link feeding an upstream Info-sheet constant or Result scalar into a curve-fit constant, normalization anchor, or graph annotation.
- **Hougaard skewness ($|g_1|$):** A third-moment nonlinearity measure showing whether a parameter's sampling distribution departs from Gaussian symmetry (Hougaard 1985; Ratkowsky 1990).
- **Info sheet:** A Navigator sheet pairing structured experiment metadata (key/value constants linkable as analysis hooks) with free-form study notes.
- **IRLS (Iteratively Reweighted Least Squares):** The optimization loop used by logistic regression, Poisson regression, nonlinear Poisson deviance fitting, and robust Cauchy regression (Green 1984).
- **Kenward–Roger approximation:** A small-sample adjustment to denominator degrees of freedom and covariance for unbalanced REML mixed-effects models (Kenward & Roger 1997).
- **Levenberg–Marquardt (trust-region):** A damped nonlinear least-squares solver whose trust-region steps interpolate between Gauss–Newton and gradient-descent steps (Levenberg 1944; Marquardt 1963; Moré 1978).

---

## M–Z {#glossary-m-z}

- **Mauchly's *W*:** A likelihood-ratio test of sphericity ($\text{Cov}(\Delta Y) \propto I$) for repeated-measures ANOVA with $k \ge 3$ conditions (Mauchly 1940).
- **MCP (Model Context Protocol):** An open JSON-RPC 2.0 interface over stdio for tools, resources, and prompts, provided by `curvebook-cli mcp` ([Automation: MCP](automation/mcp.md)).
- **MICE PMM (Multiple Imputation by Chained Equations — Predictive Mean Matching):** Iterative imputation of missing entries in a Multiple Variables table producing $m \ge 2$ completed datasets, with fits pooled by Rubin (1987) and Barnard–Rubin (1999) rules.
- **Multiple Variables table:** A tidy observational table with one row per subject and one column per typed variable (continuous, categorical, label, or calculated).
- **Negative Binomial (NB2) GLM:** A count regression model with quadratic variance $\text{Var}(Y \mid x) = \mu + \mu^2/\theta$, fitted by alternating IRLS regression and profile-likelihood dispersion $\theta$, with a boundary-mixture likelihood-ratio test against Poisson regression (Lawless 1987; Self & Liang 1987).
- **NIST StRD (Statistical Reference Datasets):** Certified benchmark datasets (univariate, ANOVA, linear, and nonlinear least squares) from the U.S. National Institute of Standards and Technology used to verify CurveBook's numerical accuracy.
- **$\text{NNTB}$ / $\text{NNTH}$ (Number Needed to Treat / Harm):** The reciprocal of absolute risk reduction, $1/|\text{RD}|$, with inverted Newcombe Wilson-score confidence bounds (Altman 1998) that include rays through $\infty$ when RD spans 0.
- **Origin badge:** A read-only Navigator label (`From …`) or cell tooltip (`Source well: <well>`) recording which external project, `.prism`/`.pzfx` import, or microplate well a sheet or cell came from.
- **Passing–Bablok regression:** A nonparametric, outlier-resistant method-comparison regression based on median slopes, paired with Kolmogorov CUSUM linearity diagnostics (Passing & Bablok 1983).
- **Piepho algorithm:** See [Compact Letter Display](#glossary-a-c).
- **Profile-likelihood CI (Venzon–Moolgavkar):** An asymmetric contour confidence interval traced by varying one parameter and re-optimizing nuisance parameters until $\text{SS}(\theta_j)$ crosses the critical *F* or deviance threshold, reporting an open bound when an endpoint is unbounded (Venzon & Moolgavkar 1988).
- **Quick statistics:** Live status-bar summary (active count, excluded count, sum, mean, SD, SEM, median, minimum, and maximum) for the currently selected numeric table cells.
- **REML (Restricted Maximum Likelihood):** A variance-component estimator for mixed models that accounts for fixed-effects degrees of freedom to avoid maximum likelihood's downward bias; bounding negative variance estimates at zero (the default) can introduce slight positive bias. CurveBook supports compound-symmetry, first-order autoregressive (AR(1)), and unstructured within-subject covariance (Patterson & Thompson 1971; Wolfinger 1993).
- **Results sheet:** A read-only multi-tab sheet holding statistical outputs, assumption checklists, and linkable scalars computed from an upstream data table.
- **RMST (Restricted Mean Survival Time):** Expected event-free time up to a finite horizon $\tau$, equal to $\int_0^\tau S(t)\,dt$ under a Kaplan–Meier curve, reported with Greenwood variance and two-group $\Delta\text{RMST}$ contrasts (Klein & Moeschberger 2003; Royston & Parmar 2013).
- **ROUT outlier elimination:** A three-stage outlier method that fits robust Cauchy regression, applies Benjamini–Hochberg FDR control to the ~30% of RSDR-scaled residuals furthest from the curve to flag *candidate* outliers (~1–3% false-flag rate on clean Gaussian data at $Q = 1\%$), and refits the remaining observations by least squares (Motulsky & Brown 2006).
- **RSDR (Robust Standard Deviation of Residuals):** A robust residual scale equal to the 68.27th percentile of sorted $|r_i|$ multiplied by $N/(N - K)$, used by robust regression and ROUT.
- **Schoenfeld residuals:** Covariate-specific residuals from a Cox proportional hazards model tested for zero slope over transformed time to check the proportional-hazards assumption (Schoenfeld 1982; Grambsch & Therneau 1994).
- **Linked sheets:** The upstream source data/Info sheets and downstream results, graphs, and page layouts connected to a scoped sheet, displayed in the **Linked sheets** pane.
- **Significance stars:** Optional `*`/`ns` annotations on *P*-value cells and in methods reports. CurveBook reports numeric *P* values without stars or bolding by default; opt in per analysis in **Analyze › Change Analysis Parameters…**.
- **Split Workspace:** A side-by-side desktop view (`Cmd/Ctrl+\`, **Window › Split Comparison**) pairing the active data or results sheet with a linked graph so edits and highlights update live.
- **Subcolumn mode:** How replicate or pre-summarized subcolumns are stored per dataset: **Single (Y)**, **Replicates**, **Mean / SD**, **Mean / SEM**, **Mean / SD / N**, **Mean / SEM / N**, **Mean / %CV / N**, **Mean / -Err / +Err**, **Mean / Lower / Upper**, or **Median / Q1 / Q3**.
- **Table Type / Table Format:** Desktop interface labels for a data table's [archetype](#glossary-a-c) and [subcolumn mode](#glossary-m-z).
- **Template (`.cbtemplate`):** A reusable CurveBook project preserving table structures, `=` formulas, analysis settings, and graph/layout styles while stripping raw experimental measurements.
- **WAL (Write-Ahead Log):** A directory-based crash-recovery journal (`snapshot.curvebook`, CRC-32 `ops.journal`, `curvebook.lock`) preserving unsaved desktop edits between explicit saves.
- **Welch–Satterthwaite degrees of freedom:** Fractional denominator degrees of freedom correcting two-sample *t*-tests and one-way ANOVA for unequal variances (Welch 1947, 1951; Satterthwaite 1946).
- **Youden's *J*:** The ROC cutoff criterion $J = \text{Sensitivity} + \text{Specificity} - 1$. Choosing the threshold that maximizes *J* on the same sample is data-driven and exploratory, and introduces optimism bias in the resulting sensitivity and specificity estimates (Youden 1950; Ewald 2006).
