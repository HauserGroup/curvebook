# Column statistics & group comparisons

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Descriptive statistics, normality and outlier checks, one-sample and two-group comparisons, one-way ANOVA, nested tests, Bland–Altman, ROC curves, Levene variance tests, frequency distributions, P-value stacks, and statistical power — matching the **Column** group in **Analyze › Analyze…**. Shared settings (`confidence_level`, `multiplicity`, `selected_data_sets`) are documented in [Statistical analyses reference](../analyses.md).

---

## Column descriptive statistics, normality, and one-sample tests {#analysis-descriptive-stats}

This analysis summarizes the distribution of each column, tests for Gaussian or lognormal distributions, produces Q–Q plot coordinates, and can run one-sample tests against a hypothetical value. It works with Column, XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `descriptive-stats`](../registry/tables.html#analysis-kind-descriptive-stats)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `descriptive_stats` (the preferred name), `descriptive`, or `column_stats`.
- **Options and defaults:**
  - `aggregation` controls how replicate subcolumns are handled:
    - `RowMeans` (default) first collapses replicate subcolumns to their row means.
    - `PerSubcolumn` summarizes each replicate subcolumn separately.
    - `PooledGrandSample` pools all active replicates into one sample.
  - `custom_upper_percentile` is an optional $p_{\text{hi}} \in [50.0, 100.0)$. When set, the analysis reports the Hyndman–Fan Type-6 quantiles $(100 - p_{\text{hi}}, p_{\text{hi}})$ (`p(n + 1)` linear interpolation, matching standard quartiles). It is unset by default.
  - `run_normality_battery` is a boolean (default `true`). Set `normality_only` to skip the descriptive tables and report only the normality and lognormality tests. Set `emit_qq_tabs` to add both the `normal-qq` and `lognormal-qq` coordinate tabs.
  - `hypothetical_value` is an optional finite $\mu_0$ (unset by default). When set, the analysis also runs a one-sample Student *t* test and a Wilcoxon signed-rank test.
  - `visible_metrics` toggles which of the 12 descriptive statistic groups (`min_max_range`, `quartiles`, `mean_sd_sem`, `ci_of_mean`, `ci_of_sd`, `ci_of_median`, `cv_percent`, `geometric_mean`, `harmonic_mean`, `quadratic_mean`, `skewness_kurtosis`, `sum`) appear in the summary table (all `true` by default; `Number of values` and `Excluded values` always remain visible).
  - `significant_digits` is an optional integer in `1..=15` (default `None`, automatic) controlling displayed numeric precision on descriptive statistics tables and embedded result tables while keeping stored values full-precision `f64`.
  - `save_as_default` is a boolean (default `false`); when enabled in the desktop UI, saves the current descriptive statistics configuration into user preferences to seed future Descriptive Statistics analyses.
  - `bootstrap_ci`: optional deterministic nonparametric bootstrap confidence interval for the sample median (`{ "method": "bca" | "percentile", "resamples": 2000, "seed": 42 }`; default `method` is `bca`, `resamples` is bounded to `200..=50_000`, and `seed` is bounded to `0..=9_007_199_254_740_991` so scalar and JSON numbers remain exact). Requires raw replicate observations (not pre-summarized tables).
- **Reported outputs:**
  - **Descriptive Summary** (`desc-summary` or `desc-pooled`):
    - $N$, Minimum, 25% Percentile, Median, 75% Percentile, Maximum, Interquartile Range (IQR), Range, Sum, Mean, Std. Deviation, Std. Error of Mean, and %CV.
    - The `conf%` CI of the mean, the `conf%` CI of the SD ($\chi^2$ normal-theory interval), and an exact discrete binomial order-statistic CI of the median (for $n \ge 3$), alongside its achieved coverage percentage (which can be below `conf%` for very small $n$).
    - When `bootstrap_ci` is enabled on raw observations: the `conf%` Bootstrap CI of Median (`BCa` or `Percentile`), `Bootstrap SE of Median`, `Bootstrap resamples (B)`, and `Bootstrap seed`. If a column's bootstrap median CI cannot be computed (for example a degenerate BCa bias correction when all resamples lie on one side of the observed median), the cell displays `N/A (<reason>)` with a per-column footnote rather than leaving the cell blank.
    - Geometric Mean, Geometric SD Factor, and the CI of the geometric mean (when all values are $> 0$); Harmonic Mean and its CI (when valid); Quadratic Mean (RMS) and its CI.
    - Skewness ($G_1$) and excess kurtosis ($G_2$).
  - **Diagnostics** (`normality`): The Shapiro–Wilk $W$ ($3 \le n \le 5000$), D'Agostino–Pearson $K^2$ ($n \ge 8$), Anderson–Darling $A^{2*}$ ($n \ge 8$), and Lilliefors Kolmogorov–Smirnov $D$ ($n \ge 5$) tests, applied to the raw data and, when all values are strictly positive, to $\ln(Y)$. The tab also reports the normal-versus-lognormal log-likelihood ratio and the relative likelihood.
  - **Normal & Lognormal Q–Q** (`normal-qq`, `lognormal-qq`): Blom (1958) plotting positions $p_i = (i - 3/8)/(n + 1/4)$ and expected normal values ($\bar{x} + s \cdot z_i$) and lognormal values on both the $\ln(Y)$ and original scales, used by `NormalQqPlot` and `LognormalQqPlot`.
  - **Summary** (`one-sample`): When `hypothetical_value` is set, this tab reports the one-sample *t* test ($t, \text{df}, P$) and the Wilcoxon signed-rank test ($W = W^+ - W^-, P$), omitting zero differences ($y_i = \mu_0$).
  - **Scalars:** Per-data-set `N`, plus `Mean`, `Median`, `SD`, and `SEM` (omitted when `normality_only` is set). When `bootstrap_ci` is enabled, CurveBook emits per-data-set `BootstrapMedianLower`, `BootstrapMedianUpper`, `BootstrapMedianSe` (when computed), plus `BootstrapResamples` and `BootstrapSeed`. When the normality battery runs, CurveBook emits per-data-set `DAgostinoPearsonK2`, `DAgostinoPearsonP`, `ShapiroWilkW`, `ShapiroWilkP`, `AndersonDarlingA2` (unadjusted $A^2$), `AndersonDarlingA2Star` (Stephens-modified $A^{2*}$), `AndersonDarlingP`, `KolmogorovSmirnovD`, and `KolmogorovSmirnovP`. Strictly positive columns also emit matching `Lognormal*` keys, along with `ImpossibleNonPositiveCount`, `NormalVsLognormalLogLR`, `PNormal`, and `PLognormal`.
- **Diagnostic checks:** For each column, the checklist reports the Shapiro–Wilk result (pass if $P > \alpha$, warning if $P \le \alpha$) and lists any non-numeric text cells that were ignored.
- **Edge cases and limits:**
  - On [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N), CurveBook reconstructs the exact pooled mean, SD, SEM, $N$, and CI of the mean. Nonparametric quantiles, medians, Q–Q plots, bootstrap median CIs, and the normality and Wilcoxon tests need raw values, so they are omitted (and setting `bootstrap_ci` on a pre-summarized table returns a validation error).
  - Bootstrap resampling requires $n \ge 2$ and is bounded to $n \le 20{,}000$ observations per column and $B \cdot n \le 10^8$ draws; BCa median intervals use an exact $O(n \log n)$ closed-form jackknife.
  - For a zero-variance column, the analysis reports the constant summaries and leaves out the *t* statistics. A column with no finite numeric values returns an empty-input error.
- **References and verification:**
  - References: Hyndman & Fan (1996) Type-6 quantiles; Efron (1987), Efron & Tibshirani (1993) & DiCiccio & Efron (1996) (Percentile and BCa bootstrap); Royston (1995) AS R94; D'Agostino, Belanger & D'Agostino (1990); Anscombe & Glynn (1983); Stephens (1986); Lilliefors (1967) & Dallal & Wilkinson (1986); Pratt (1959) & Hollander, Wolfe & Chicken (2014); Kirkwood (1979).
  - Verified against: NIST StRD Univariate benchmarks, `R 4.6.1` (percentile and BCa bootstrap intervals, $B = 9999$), `SciPy 1.18.1` (`normaltest`, `anderson`, `scipy.stats.bootstrap`), `mpmath` exact BCa formulas, and `statsmodels 0.15.0` (`normal_ad`, `lilliefors`) ([verification overview](../../evidence/overview.md)).

---

## Outlier detection (Grubbs and ROUT) {#analysis-outlier-detection}

This analysis screens each column on its own for one or more univariate outliers. It offers the normal-theory Grubbs extreme studentized deviate (ESD) test and the robust ROUT method, which controls the false discovery rate. It works with Column, XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `outlier-detection`](../registry/tables.html#analysis-kind-outlier-detection)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `outliers` (the preferred name), `outlier`, `rout`, or `grubbs`.
- **Options and defaults:**
  - Select the outlier method via the `kind` shorthand above (`rout` by default, or `grubbs`) or via a typed structured analysis-kind JSON object (`method` is not a top-level option key).
  - ROUT (`kind: "rout"`, default): `fdr_q_percent` lies in $(0.0, 100.0]$, with a default of `1.0` ($Q = 1\%$). Column ROUT accepts $Q \in (0, 100]$, whereas ROUT in curve fitting is limited to $Q \in (0, 50]$.
  - Grubbs (`kind: "grubbs"`): `alpha` lies in $(0.0, 1.0)$ (default `0.05`). The boolean `iterative` is `false` by default, which tests for a single outlier; `true` runs the sequential ESD procedure.
- **Reported outputs:**
  - **Summary** (`outliers`, titled "Identified Outliers"): for each flagged value, the column, the 1-based row index, the observed value, the test statistic ($G$, or $t_i = |y_i - M| / \text{RSDR}$ for ROUT), and the threshold or *P* value (the Grubbs $G_{\text{crit}}$, or the raw two-sided Student-*t* *P* value for ROUT, which flags observations using the Benjamini–Hochberg step-up rule at $Q$).
  - Scalars: `OutlierCount` for each column, plus `RobustCenter` and `RSDR` for ROUT.
- **Diagnostic checks:** The checklist notes the normality assumption behind Grubbs and describes the ROUT screen, which estimates the robust center via Cauchy/Lorentzian IRLS initialized at the median, uses the 68.27th-percentile RSDR, and examines the furthest 30% of observations. It also reports how many outliers were found. Whether a flagged cell should be excluded is a decision for the experimenter, based on how the data were collected.
- **Edge cases and limits:**
  - Both methods need at least $n \ge 3$ active values. Grubbs reports zero outliers when $\text{SD} = 0$.
  - ROUT resists masking when several extreme outliers are present. When the clean core of the data has zero spread, ROUT avoids division by zero and still flags points that lie off the constant value. Non-numeric cells are ignored and noted in the checklist.
- **References and verification:**
  - References: Grubbs (1969); Rosner (1983) generalized ESD; Motulsky & Brown (2006) ROUT; Benjamini & Hochberg (1995).
  - Verified against: the NIST/SEMATECH e-Handbook Grubbs benchmark and the Motulsky & Brown (2006) ROUT reference cases ([verification overview](../../evidence/overview.md)).

---

## Two-group and one-sample comparisons {#analysis-two-group-comparison}

This analysis compares two independent groups, two matched sets of values, or one group against a hypothetical location. It offers parametric tests, lognormal and ratio tests, and nonparametric rank and distribution tests. It works with Column and Multiple Variables tables. In a long-format Multiple Variables table, `mv_group_column` and `mv_response_column` split the response by a two-level factor (see [Analysis Registry: `two-group-comparison`](../registry/tables.html#analysis-kind-two-group-comparison)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `unpaired_t` (the preferred name), `t_test`, `unpaired_t_test`, `welch_t`, `paired_t`, `ratio_paired_t`, `one_sample_ratio_t`, `lognormal_unpaired_t`, `lognormal_welch_t`, `mann_whitney`, `brunner_munzel`, `wilcoxon`, `wilcoxon_matched_pairs`, `kolmogorov_smirnov`, `ks`, `ks_two_sample`, `paired_sign_test`, `sign_test`, `one_sample_t`, or `one_sample_wilcoxon`.
- **Options and defaults:**
  - Variant selection: choose the test via one of the `kind` shorthands above (default `unpaired_t`) or a typed structured analysis-kind JSON object (`method` is not an accepted option key).
  - `two_tailed`: boolean (default `true`). A one-tailed Mann–Whitney or Wilcoxon test evaluates the tail in the direction the sample points; `brunner_munzel` also accepts `alternative` (`two_sided`, `greater`, or `less`), `permutation_p` (boolean, default `false` for the asymptotic Student-*t* approximation; when `true`, runs the Neubert & Brunner 2007 studentized permutation test), `permutation_count` (`100..=100_000`, default `10_000` when exact enumeration exceeds the count), and `permutation_seed` (optional deterministic 64-bit integer seed).
  - `compute_effect_sizes`: boolean (default `true`). Unpaired parametric tests report Cohen's $d$ (standardized by pooled SD), Hedges' $g$, Glass's $\Delta$ (standardized by group A's SD) with noncentral-*t* CIs, and $R^2$ ($\eta^2$). Paired *t*-tests report $d_z$ and $g_z$ with noncentral-*t* CIs. Mann–Whitney reports both rank-biserial $r$ and Cliff's $\delta$; Wilcoxon matched-pairs reports rank-biserial $r$ only; Brunner–Munzel reports the stochastic superiority / relative effect $\hat{p} = P(A < B) + \frac{1}{2} P(A = B)$ with its confidence interval.
  - `mv_group_column` and `mv_response_column` (Multiple Variables tables), and `hypothetical` (one-sample tests).
  - `equivalence`: optional Two One-Sided Tests (TOST) equivalence testing specification (`{ "lower": -0.5, "upper": 0.5, "unit": "raw" | "standardized" }`, requiring finite `lower < upper`; default `unit` is `"raw"`). Supported for `unpaired_t`, `welch_t`, `paired_t`, and `one_sample_t`. Standardized bounds are converted to raw units using the pooled SD (unpaired Student and Welch), the SD of paired differences (`paired_t`), or the sample SD (`one_sample_t`).
  - `bootstrap_ci`: optional deterministic nonparametric bootstrap confidence interval specification (`{ "method": "bca" | "percentile", "resamples": 2000, "seed": 42 }`; default `method` is `bca`, `resamples` is bounded to `200..=50_000`, and `seed` is bounded to `0..=9_007_199_254_740_991`). Supported for two-group comparisons on raw replicate observations; rejected for one-sample tests and pre-summarized tables.
  - `bayes_factor`: optional default two-sided Jeffreys–Zellner–Siow (JZS) Bayes factor (`{ "prior_scale_r": 0.7071 }` or boolean `true` for the default medium scale $r = \sqrt{2}/2$; presets $\sqrt{2}/2$, $1$, $\sqrt{2}$). Supported for one-sample, paired, and pooled unpaired Student *t*-tests (including log-scale Student *t*-tests); disabled for Welch unequal-variance *t*-tests (no standard JZS form) and nonparametric tests.
- **Reported outputs:**
  - **Summary** (`two-group`, `paired-t`, `mann-whitney`, `brunner-munzel`, and similar): the group means or medians; the difference or ratio of means, the Hodges–Lehmann shift, or the Brunner–Munzel relative effect $\hat{p}$, with its CI; the test statistic ($t, U, W, D_{\text{KS}}, S$); $\text{df}$; and the *P* value. For `brunner_munzel`, the tab also reports placement variances $S_1^2$ and $S_2^2$, $\text{SE}(\hat{p})$, and (when `permutation_p` is `true`) both the permutation and asymptotic *t* *P* values, and publishes scalars `BrunnerMunzelW`, `RelativeEffect`, `DegreesOfFreedom`, and `PValue`. Under complete separation ($\hat{p} = 0$ or $1$), CurveBook applies the Neubert & Brunner (2007) zero-variance adjustment ($S_1^2 = 1/(2 n_A)$, $S_2^2 = 1/(2 n_B)$).
  - Additional diagnostics: the *F* test for equal variances and the median-centered Levene (Brown–Forsythe) test for unpaired tests; the pairing correlation $r$ and its *P* value for `paired_t` and `ratio_paired_t`; and any requested effect sizes.
  - **TOST Equivalence Test** (`tost-equivalence`, when `equivalence` is enabled): TOST method, plain-language equivalence decision (`Equivalent`, `Not equivalent`, or `Inconclusive`), overall TOST *P* value ($\max(p_{\text{lower}}, p_{\text{upper}})$), both one-sided $t$ statistics and *P* values, $\text{df}$, the $(1 - 2\alpha)$ TOST confidence interval, raw bounds, and (for standardized bounds) the specified $d$ bounds and standardizing SD basis. Published scalars: `TostPValue`, `TostTLower`, `TostPLower`, `TostTUpper`, `TostPUpper`, `TostDf`, `TostCiLower`, `TostCiUpper`, `TostBoundLowerRaw`, and `TostBoundUpperRaw`.
  - **Bootstrap Confidence Intervals** (`bootstrap-ci`, when `bootstrap_ci` is enabled): point estimate, bootstrap SE, `conf%` bootstrap CI (`BCa` or `Percentile`), method, resample count $B$, and seed for Mean difference (`BootstrapMeanDiffLower`, `BootstrapMeanDiffUpper`, `BootstrapMeanDiffSe`), Median difference (`BootstrapMedianDiffLower`, `BootstrapMedianDiffUpper`, `BootstrapMedianDiffSe`), Hedges' $g$ / $g_z$ (`BootstrapHedgesGLower`, `BootstrapHedgesGUpper`, `BootstrapHedgesGSe`), and (unpaired designs) Cliff's $\delta$ (`BootstrapCliffsDeltaLower`, `BootstrapCliffsDeltaUpper`, `BootstrapCliffsDeltaSe`), plus `BootstrapResamples` and `BootstrapSeed`.
  - **Bayes factor outputs** (when `bayes_factor` is enabled): `Bayes factor (BF10)`, `Bayes factor (BF01)`, `log10(BF10)`, and `JZS Cauchy prior scale (r)` on the summary tab (published as scalars `Log10BF10`, `BayesFactorPriorScaleR`, plus `BF10` and `BF01` when finite), plus a **Bayes Factor Robustness (BF vs r)** (`bayes-factor-robustness`) tab sweeping $r$ from $0.1$ to $2.0$ (including $\sqrt{2}/2$, $1$, and $\sqrt{2}$). When $|\ln \text{BF}_{10}|$ overflows IEEE-754 double precision ($\sim 1.8 \times 10^{308}$), the overflowing cell shows `> 1e308 (10^...)` while `log10(BF10)` (`Log10BF10`) remains exact and finite.
  - For `ratio_paired_t`, `one_sample_ratio_t`, `lognormal_unpaired_t`, and `lognormal_welch_t`, CurveBook back-transforms the results automatically and reports geometric mean ratios $\exp(\Delta \bar{y}_{\ln})$ with their CIs.

> [!NOTE]
> **Reading Bayes factors and prior scale $r$:** $\text{BF}_{10}$ is how many times more likely the observed data are under the alternative hypothesis ($H_1$: nonzero effect) than under the null ($H_0$: zero effect); $\text{BF}_{01} = 1 / \text{BF}_{10}$ expresses the reverse evidence in favor of $H_0$. Values near $1$ mean the data are inconclusive. The Cauchy prior scale $r$ sets how wide an effect size you expect under $H_1$ (larger $r$ spreads prior weight onto larger standardized effects, which tends to lower $\text{BF}_{10}$ when the observed effect is small or moderate). Always report $r$ alongside $\text{BF}_{10}$ and check the **Bayes Factor Robustness (BF vs r)** tab to see whether your conclusion holds across plausible prior scales.
- **Diagnostic checks:** The checklist reports Shapiro–Wilk normality for each group, the *F* and Levene tests of equal variance, and whether pairing was effective (with a warning if $r \le 0$ or $|r| = 1$). For small $n$ it also reports the coverage actually achieved by the exact Hodges–Lehmann CI. In ratio and lognormal tests it flags values that are not positive. When TOST or a Bayes factor cannot be evaluated at runtime (for example TOST at confidence $\le 50\%$ where $\alpha \ge 0.5$, or standardized TOST bounds with zero standardizing SD), a warning is added to the checklist and footnote while preserving the primary *t*-test result.
- **Edge cases and limits:**
  - `unpaired_t`, `welch_t`, and `one_sample_t` accept [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N). With such input the exact *F* test, TOST, and JZS Bayes factors (for `unpaired_t` and `one_sample_t`) remain available, while the Levene test and `bootstrap_ci` require raw replicates.
  - Bootstrap resampling requires $n \ge 2$ per group and is bounded to $n \le 20{,}000$ per group and $B \cdot n_{\text{total}} \le 10^8$ draws (using closed-form $O(n)$ / $O(n \log n)$ BCa jackknifes). Degenerate (zero-variance or non-finite) resamples—common for Hedges' $g$ / $g_z$ at small $n$—are omitted and counted in a footnote (matching R `boot` `NA` handling), failing only if fewer than $\max(20, B/4)$ valid replicates remain.
  - Exact Mann–Whitney permutation *P* values run for both untied and tied samples up to $N = n_a + n_b \le 250$ within bounded DP memory (Mann & Whitney 1947; Streitberg & Röhmel 1986 shift algorithm with two-sided symmetric deviation $P(|S - E[S]| \ge |S_{\text{obs}} - E[S]|)$). Above that budget, CurveBook switches to the tie- and 0.5-continuity-corrected normal approximation.
  - Exact Wilcoxon signed-rank distributions run for small zero- and tie-free samples. When $m \cdot n > 40000$, Hodges–Lehmann selection switches to $O((m+n)\log(mn))$. Incomplete paired rows are dropped listwise, and the omission is recorded in the audit notes.
- **References and verification:**
  - References: Student (1908); Welch (1947); Satterthwaite (1946); Schuirmann (1987) & Lakens (2017) (TOST equivalence); Efron (1987), Efron & Tibshirani (1993) & DiCiccio & Efron (1996) (Percentile and BCa bootstrap); Rouder et al. (2009), Jeffreys (1961) & Ly, Verhagen & Wagenmakers (2016) (JZS Bayes factors); Mann & Whitney (1947); Streitberg & Röhmel (1986); Brunner & Munzel (2000) & Neubert & Brunner (2007); Wilcoxon (1945); Pratt (1959); Hodges & Lehmann (1963); Smirnov (1948) & Hodges (1958); Dixon & Mood (1946); Cohen (1988), Hedges (1981) & Steiger & Fouladi (1997); Cliff (1993) & Wendt (1972) / Kerby (2014); Levene (1960) & Brown & Forsythe (1974a).
  - Verified against: `R 4.6.1` (`stats::ks.test`, `stats::t.test`, `pt`, `pf`, and percentile and BCa bootstrap intervals), `SciPy 1.18.1` (`scipy.stats.nct`, `scipy.stats.bootstrap`), 30-digit `mpmath.quad` log-space JZS integrals and exact BCa formulas, and published exact rank benchmarks ([verification overview](../../evidence/overview.md)).

---

## One-way ANOVA and nonparametric equivalents {#analysis-one-way-anova}

This analysis compares $k \ge 2$ groups. Groups in independent columns are compared with ordinary ANOVA, Brown–Forsythe and Welch ANOVA, or Kruskal–Wallis. Groups matched by subject rows are compared with repeated-measures ANOVA, a REML mixed model, or Friedman's test. The analysis also offers post-hoc tests, trend tests, and a compact letter display (CLD). It works with Column and Multiple Variables tables (see [Analysis Registry: `one-way-anova`](../registry/tables.html#analysis-kind-one-way-anova)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `one_way_anova` (the preferred name), `anova`, `welch_anova`, `brown_forsythe`, `rm_one_way_anova`, `repeated_measures_anova`, `lognormal_one_way_anova`, `lognormal_welch_anova`, `lognormal_rm_anova`, `kruskal_wallis`, or `friedman`.
- **Options and defaults:**
  - Variant selection: choose the model via one of the `kind` shorthands above (default `ordinary_anova`) or a typed structured analysis-kind JSON object supporting `ordinary_anova`, `brown_forsythe_and_welch`, `repeated_measures`, `lognormal_ordinary`, `lognormal_welch_bf` (alias `lognormal_welch_anova`), `lognormal_repeated_measures`, `kruskal_wallis`, or `friedman` (`method` is not a standalone option key).
  - `geisser_greenhouse`: boolean; applies to `repeated_measures` and `lognormal_repeated_measures`.
  - `mixed_effects_reml`: boolean (default `false`). REML is used automatically when repeated-measures subjects have missing cells; setting this option also requests it for complete tables.
  - `df_method`: `kenward_roger` (default) or `satterthwaite`.
  - `residual_covariance`: `compound_symmetry` (default), `unstructured`, or `ar1` (first-order autoregressive, $\text{corr} = \rho^{|i - j|}$ fitted by profile REML). The unstructured model uses the Pinheiro–Bates log-Cholesky REML parameterization and falls back automatically to compound symmetry when it is under-identified.
  - `compute_effect_sizes`: boolean. Reports $\eta^2$ with its noncentral-*F* CI, $\omega^2$ (clamped to $\ge 0$), and Cohen's $f$, or $\varepsilon^2$ and Kendall's $W$ for rank tests.
  - `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`.
- **Reported outputs:**
  - **ANOVA Table** (`anova-table`, `unequal-var-anova`, `rm-one-way-anova`, `kruskal-wallis`, `friedman`): treatment, residual, and total SS, df, and MS; the test statistic ($F$, Welch's $W$, Brown–Forsythe $F^*$, Kruskal–Wallis $H$, or Friedman's $\chi^2_F$); and the *P* value.
  - **Diagnostics:** for unpaired ANOVA, Bartlett's test and the Brown–Forsythe (median-centered Levene) test of equal variances; for repeated-measures ANOVA, Mauchly's $W$ and the Greenhouse–Geisser $\hat{\varepsilon}$ and Huynh–Feldt $\tilde{\varepsilon}$ sphericity estimates.
  - **Parameters and CIs** and **Covariance Matrix**: the REML variance components (including `ar1-reml` with $\sigma^2$, lag-1 autocorrelation $\rho$, REML log-likelihood, AIC, and BIC) or the estimated residual covariance and correlation matrices (`ar1-reml-covariance`, `ar1-reml-correlation`, or unstructured matrices).
  - **Multiple Comparisons:** pairwise differences of means or of ranks, SEs, raw and adjusted *P* or *q* values, simultaneous CIs (omitted for step-down procedures such as `holm_bonferroni`, `holm_sidak`, `newman_keuls`, and `duncan`, for which simultaneous CIs are not defined; Duncan's multiple range test uses protection levels $\alpha_p = 1 - (1 - \alpha)^{p - 1}$ and does not guarantee strong FWER control for $k > 2$), and Piepho (2004) CLD letter groups.
- **Diagnostic checks:** The checklist reports Shapiro–Wilk normality for each group, homogeneity of variance, and sphericity (with a warning when $\hat{\varepsilon} < 0.75$). It also flags REML variance estimates at the zero boundary or search limit, `ar1` designs where only even time lags are observed (reporting identifiable $|\rho|$ and $\rho^2$ because the sign of $\rho$ is unidentifiable), and rows dropped listwise in repeated-measures analyses without REML and in Friedman's test.
- **Edge cases and limits:**
  - `ordinary_anova` and `brown_forsythe_and_welch` accept [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N). The normality and Levene checks, which need raw values, are then omitted.
  - REML handles unbalanced designs with missing cells automatically. When timepoints are collinear or degenerate, `unstructured` falls back to `compound_symmetry` and records the reason; `ar1` drops all-missing timepoints and notes them in the checklist. Friedman's test drops incomplete rows listwise.
  - Kruskal–Wallis evaluates exact conditional permutation *P* values for small samples ($k = 2$ up to $N \le 250$; $k = 3$ up to $N \le 25$; $k \ge 4$ within bounded meet-in-the-middle splits, covering designs such as $(5,5,5,5)$ and $(3,3,3,3,3)$ with or without ties). Above that budget, it falls back to the tie-corrected $\chi^2(k - 1)$ approximation.
- **References and verification:**
  - References: Zar (2010); Welch (1951); Levene (1960) & Brown & Forsythe (1974a,b); Steiger (2004); Mauchly (1940); Greenhouse & Geisser (1959); Huynh & Feldt (1976); Patterson & Thompson (1971); Wolfinger (1993); Pinheiro & Bates (1996, 2000); Kenward & Roger (1997); Fai & Cornelius (1996); Kruskal & Wallis (1952); Iman, Quade & Alexander (1975); Streitberg & Röhmel (1986); Baglivo, Olivier & Pagano (1992); Meyer & Seaman (2013); Friedman (1937); Holm (1979); Duncan (1955); Tukey (1949/1953) & Kramer (1956); Newman (1939) & Keuls (1952); Dunnett (1955, 1980); Games & Howell (1976); Tamhane (1979); Dunn (1964); Piepho (2004).
  - Verified against: NIST StRD ANOVA benchmarks and `R 4.6.1` (`stats`, `nlme`, `oneway.test`, `kruskal.test`, `friedman.test`, `p.adjust`, `ptukey`) ([verification overview](../../evidence/overview.md)).

---

## Nested *t*-test and nested one-way ANOVA {#analysis-nested-comparison}

This analysis fits a hierarchical mixed-effects model that separates the fixed treatment effect from the random variance between biological units (subclusters) and the technical residual variance within them. Modeling the hierarchy in this way prevents pseudoreplication. For two groups it runs a nested *t* test ($t = \sqrt{F}$, carrying the sign of the difference); for $k \ge 3$ groups it runs a nested one-way ANOVA with post-hoc tests. It works only with Nested tables (see [Analysis Registry: `nested-comparison`](../registry/tables.html#analysis-kind-nested-comparison)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `nested_anova` (the preferred name), `nested_t`, or `nested`.
- **Options and defaults:**
  - `two_group_t_test`: boolean (default `false`). When `true`, exactly 2 treatment groups must be selected.
  - `df_method`: `kenward_roger` (default) or `satterthwaite`.
  - `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs` (for $k \ge 3$).
- **Reported outputs:**
  - **ANOVA Table** (`nested-anova`): SS, numerator df ($k - 1$, subcluster df, and technical error df), MS, $F$, and *P* values for groups, subclusters within groups, and the technical residual.
  - **Nested *t*-Test Summary** (`nested-t-summary`, for `nested_t`): mean difference, SE, signed $t$, Kenward–Roger or Satterthwaite denominator df, *P* value, and `conf%` CI of the mean difference.
  - **Parameters and CIs** (`variance-components`): the REML variance components $\hat{\sigma}^2_{\text{subcluster}}$ and $\hat{\sigma}^2_{\text{error}}$, their SDs, each as a percentage of the total variance, and the denominator df by both the Kenward–Roger and Satterthwaite methods. `ICC (subcluster)` is reported as a linkable scalar and in the diagnostic checklist.
  - **Multiple Comparisons:** pairwise group comparisons using REML GLS group means, REML covariance contrast SEs, and per-contrast Kenward–Roger or Satterthwaite df.
- **Diagnostic checks:** The checklist reports the ICC that measures clustering of biological relative to technical variation (it passes when $\text{ICC} > 0.05$) and whether a REML variance estimate reached a boundary (zero or the search limit).
- **Edge cases and limits:** REML models unequal numbers of technical replicates per subcluster, and unequal numbers of subclusters per group, directly rather than pooling them without weights. Non-numeric and excluded replicates are ignored.
- **References and verification:**
  - References: Zar (2010); Satterthwaite (1946); Kenward & Roger (1997).
  - Verified against: `R 4.6.1` (REML, Kenward–Roger, and hierarchical group-mean variance benchmarks) ([verification overview](../../evidence/overview.md)).

---

## Bland–Altman method comparison {#analysis-bland-altman}

This analysis measures agreement between two quantitative assays applied to the same subjects. It plots each difference ($A - B$, or the percentage difference $100 \cdot (A - B) / ((A + B)/2)$) against the pair average $(A + B) / 2$ and reports the mean bias and the limits of agreement, $\text{LoA} = \text{bias} \pm z_{1-\alpha/2} \cdot \text{SD}_{\text{diff}}$. It works with Column, XY, and Multiple Variables tables (see [Analysis Registry: `bland-altman`](../registry/tables.html#analysis-kind-bland-altman)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `bland_altman` (the preferred name) or `stats.bland_altman`.
- **Options and defaults:**
  - `column_a`: 0-based index of method *A* (default `0`).
  - `column_b`: 0-based index of method *B* (default `1`).
  - `percent_difference`: boolean. `false` (the default) plots `A - B`; `true` plots the percentage difference.
  - `xy_compare_x_vs_y`: optional boolean for XY tables. `true` compares $X$ with $Y_0$; `false` compares `Y[column_a]` with `Y[column_b]`. When it is unset, CurveBook compares $X$ with $Y_0$ if the table has one $Y$ dataset, and compares two $Y$ datasets otherwise.
- **Reported outputs:**
  - **Summary** (`bland-altman-summary`): the number of pairs $n$; the mean bias with its SE and `conf%` *t*-based CI; the SD of the differences; and the lower and upper limits of agreement with their Bland–Altman (1999) *t*-based CIs.
  - **Residuals** (`bland-altman-coordinates`): the (average, difference) scatter coordinates for each pair.
- **Diagnostic checks:** The checklist checks whether $n \ge 10$ (passing when $n \ge 10$, warning otherwise) with a note on the normality and constant-variance assumptions, and records how many incomplete pairs or ignored text cells were filtered out.
- **Edge cases and limits:** With `percent_difference: true`, the analysis requires strictly positive measurements ($A > 0$ and $B > 0$) and rejects any non-positive pair. Incomplete rows are skipped. Pre-summarized tables are rejected, because the method needs matched pairs from individual subjects.
- **References and verification:**
  - References: Bland & Altman (1986, 1999).
  - Verified against: `R 4.6.1` and Bland & Altman (1986) Table 1 ([verification overview](../../evidence/overview.md)).

---

## ROC curve analysis {#analysis-roc-curve}

This analysis builds an empirical receiver operating characteristic (ROC) curve from a column of negative controls and a column of positive cases. It reports the trapezoidal AUC with its SE, CI, and *P* value against $\text{AUC} = 0.5$, the cutoff that maximizes Youden's $J$, and a full table of thresholds. It works with Column and Multiple Variables tables (see [Analysis Registry: `roc-curve`](../registry/tables.html#analysis-kind-roc-curve)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `roc`.
- **Options and defaults:**
  - `ci_method`: `de_long` (default; the nonparametric structural-components variance of DeLong et al. 1988), `hanley_mc_neil` (the exponential approximation of Hanley & McNeil 1982), or `newcombe` (Newcombe 2006 Part 2 Method 5 score-type confidence interval and matching score test at $\text{AUC} = 0.5$).
- **Reported outputs:**
  - **Summary** (`roc-summary`): AUC, SE, the `conf%` CI of the AUC, the *P* value for $\text{AUC} = 0.5$, and the optimal cutoff with its sensitivity, specificity, and maximum Youden's $J = \text{Sens} + \text{Spec} - 1$.
  - **Curve Coordinates** (`roc-coordinates`): a threshold table (Cutoff, Sensitivity, Specificity, 1 - Specificity, Youden J, PPV, NPV, LR+) and the curve points for plotting.
- **Diagnostic checks:** The checklist reports the sample sizes ($n_{\text{controls}}$ and $n_{\text{cases}}$) and flags $\text{AUC} < 0.5$ (the analysis assumes higher values indicate cases). For `de_long` and `hanley_mc_neil`, it warns when $n_{\text{controls}} < 2$ or $n_{\text{cases}} < 2$ or when complete separation yields $\text{SE} = 0$, reporting a boundary-aware Wilson score CI on $\min(n_{\text{controls}}, n_{\text{cases}})$ and a Mann–Whitney $U$ *P* value. Under `newcombe`, the score equation handles $\text{AUC} = 1$ natively, and single-subject groups use the Newcombe score CI with an exact Mann–Whitney *P* value.
- **Edge cases and limits:** Ties at a threshold are handled with midpoint ranks. LR+ is left blank when $\text{Specificity} = 1$. Default `de_long` requires at least 2 observations in each group (`n_controls >= 2` and `n_cases >= 2`); `hanley_mc_neil` and `newcombe` accept single-subject groups ($n \ge 1$).
- **References and verification:**
  - References: DeLong, DeLong & Clarke-Pearson (1988); Hanley & McNeil (1982); Newcombe (2006); Youden (1950).
  - Verified against: `R 4.6.1` and published DeLong, Hanley–McNeil, and Newcombe benchmarks ([verification overview](../../evidence/overview.md)).

---

## Levene / Brown–Forsythe variance test {#analysis-levene-test}

This analysis tests the null hypothesis that the selected groups have equal population variances. Each selected column of a Column table with raw replicates, or each numeric variable of a Multiple Variables table, is one group. Pre-summarized Column subcolumns are rejected, because the absolute deviations must be computed from individual replicates (see [Analysis Registry: `levene-test`](../registry/tables.html#analysis-kind-levene-test)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `levene` (the preferred name), `levene_test`, `stats.levene`, `levene_median`, `brown_forsythe_variance`, `brown_forsythe_levene`, `variance_homogeneity`, or `equal_variance_test`, all of which center on the median. `levene_mean` centers on the mean.
- **Options and defaults:**
  - `center`: `median` (default; the Brown–Forsythe test) or `mean` (Levene's original test).
  - `selected_data_sets`: the columns to compare. An empty list selects every column, or every numeric variable on a Multiple Variables table.
- **Reported outputs:**
  - **Summary** (`levene-summary`): the method, the center, the number of groups $k$, the total $N$, $F$, $\text{DFn} = k - 1$, $\text{DFd} = N - k$, the *P* value, and the decision at $\alpha$.
  - **Descriptive Summary** (`levene-groups`): for each group, $n$, the center, the mean absolute deviation, and the SD.
  - Scalars: `F`, `DFn`, `DFd`, `P value`, `Groups`, `Total N`, and, for each group, `N`, `Center`, and `Mean abs deviation`.
- **Diagnostic checks:** The checklist reports the equal-variance decision, warns when any group has fewer than 5 values, notes that mean centering is sensitive to skewness, and lists excluded or ignored cells.
- **Edge cases and limits:**
  - Fewer than 2 groups, or any group with $n < 2$, fails with an insufficient-sample-size error.
  - If the absolute deviations have no spread within groups (for example, constant groups, or groups that all have size 2), the analysis fails with a zero-variance error instead of returning an undefined $F$.
  - Tables other than Column and Multiple Variables are rejected.
- **References and verification:**
  - References: Levene (1960); Brown & Forsythe (1974a); Zar (2010, ch. 10).
  - Verified against: `SciPy 1.18.1` (`scipy.stats.levene`) and `R 4.6.1` (`anova(lm(|x - c| ~ g))`) ([verification overview](../../evidence/overview.md)).

---

## Frequency distribution {#analysis-frequency-distribution}

This analysis partitions numeric observations into uniform right-closed intervals $[e_0, e_1], (e_1, e_2], \dots, (e_{k-1}, e_k]$ and tabulates bin counts, relative frequencies, percentages, probability densities, and cumulative distributions. It can overlay a fitted Gaussian density or cumulative curve parameterized by each series' sample mean and standard deviation, and it can automatically create a linked histogram graph. It works with Column, XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `frequency-distribution`](../registry/tables.html#analysis-kind-frequency-distribution)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `frequency_distribution` (the preferred name), `frequency`, `histogram`, `freq_dist`, or `stats.frequency_distribution`.
- **Options and defaults:**
  - `binning_rule` (or shorthand `binning` / `bin_width`):
    - `AutoFreedmanDiaconis` (default): sets $h = 2\,\text{IQR}\,n^{-1/3}$ using Hyndman–Fan Type-7 quartiles, with $k = \lceil (\max - \min) / h \rceil$.
    - `AutoScott`: sets $h = 3.5\,s\,n^{-1/3}$ using the sample standard deviation $s$.
    - `AutoSturges`: sets $k = \lceil \log_2 n \rceil + 1$.
    - `ExplicitWidth` (`width > 0`, or shorthand `bin_width`): uses a fixed positive bin width.
  - `first_bin_center` and `last_bin_center`: optional finite bin centers that anchor or bound the uniform bin grid (unset by default so the grid spans the observed data range).
  - `output_mode` (or shorthand `output`): `Counts` (default), `RelativeFrequency` ($c_j / N$), `Percentages` ($100\,c_j / N$), `Density` ($c_j / (N\,w_j)$), `CumulativeCounts`, `CumulativeFrequency` ($\text{ECDF}(e_{j+1})$), or `CumulativePercentages`.
  - `overlay_gaussian`: boolean (default `false`). Evaluates a smooth 201-point Gaussian density or cumulative distribution curve across the bin range from each series' sample mean and SD.
  - `aggregation`: `PooledGrandSample` (default), `RowMeans`, or `PerSubcolumn` for tables with replicate subcolumns.
  - `create_histogram_graph`: boolean (default `true`). Automatically creates a linked histogram graph sheet when run through engine commands.
- **Reported outputs:**
  - **Frequency distribution** (`freq-distribution`): lower edge, upper edge, bin center, and the selected output value for every series.
  - **Bin counts, densities & cumulative distribution** (`freq-detail`): complete table of counts, relative frequencies, percentages, probability densities, cumulative counts, cumulative frequencies, and cumulative percentages per bin.
  - **Distribution summary** (`freq-summary`): per-series $N$, excluded cell count, below-first-bin and above-last-bin counts, bin count, bin width, sample mean, SD, and IQR.
  - **Analyzable Data:** an XY table with bin centers on $X$ and the selected frequency scale on $Y$, ready for downstream nonlinear curve fitting or histogram plotting.
  - **Scalars:** `Bin count`, `Bin width`, `First bin center`, `Last bin center`, `First bin edge`, `Last bin edge`, plus per-series `N`, `Mean`, `SD`, `IQR`, `Underflow`, and `Overflow`.
- **Diagnostic checks:** The checklist records the active binning rule and bin width, warns when constant data or zero IQR triggers an automatic fallback, warns when explicit bin boundaries leave active observations in underflow or overflow tails, warns if a Gaussian overlay cannot be drawn ($n < 2$ or zero variance), and lists any ignored non-numeric cells.
- **Edge cases and limits:**
  - Pre-summarized subcolumn modes require individual raw observations and are refused with a typed error.
  - Constant data ($\min = \max = c$) or a single observation ($n = 1$) uses one unit-width bin $[c - 0.5, c + 0.5]$ centered on $c$.
  - Bin configurations exceeding `10,000` bins or non-positive widths return a typed invalid-parameter error.
  - When explicit bounds omit lower-tail values, cumulative counts still include observations strictly below the first bin edge so cumulative frequency matches the exact empirical CDF at every upper bin edge.
- **References and verification:**
  - References: Sturges (1926); Scott (1979); Freedman & Diaconis (1981); Hyndman & Fan (1996).
  - Verified against: `R 4.6.1` (`hist`, `nclass.Sturges`, `nclass.scott`, `nclass.FD`, `ecdf`, `dnorm`, `pnorm`) ([verification overview](../../evidence/overview.md)).

---

## Analyze a stack of *P* values {#analysis-p-value-stack}

This analysis treats one or more numeric columns of raw *P* values $p \in [0.0, 1.0]$ from earlier hypothesis tests as families of tests. For each family it computes FWER-adjusted *P* values or FDR *q* values, ranks, and discovery flags, and it reports them in the original row order. It works with Column, XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `p-value-stack`](../registry/tables.html#analysis-kind-p-value-stack)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.pvalueStack` with `pvalue_stack` (the preferred name), `stats.pvalue_stack`, `p_value_stack`, `pvalues`, `pvaluestack`, or `stats.pvaluestack`.
- **Options and defaults:**
  - `method`: `benjamini_hochberg_fdr` (default; aliases `BH`, `fdr`), `bonferroni`, `holm_bonferroni` (alias `holm`), `hochberg`, `hommel`, `sidak`, `holm_sidak`, `two_stage_bky_fdr` (or `bky`, `benjamini_krieger_yekutieli`), or `benjamini_yekutieli_fdr` (alias `BY`). Methods `hochberg`, `hommel`, `sidak`, `holm_sidak`, BH, and BKY assume independent (or positively dependent) tests (Sarkar & Chang 1997; Sarkar 1998); `bonferroni`, `holm_bonferroni`, and BY allow arbitrary dependence.
  - `threshold`: the error-rate threshold ($\alpha$ for FWER methods, $Q$ for FDR methods), strictly inside $(0.0, 1.0)$ (default `0.05`).
  - `column`: an optional 0-based column index, used when `selected_data_sets` is omitted.
- **Reported outputs:**
  - **Summary** (`pvalue-stack-summary`): the method, the error-rate family (`FWER` or `FDR`), the threshold, the number of valid *P* values $m$, the numbers of discoveries and non-discoveries, the fraction of discoveries, the number of skipped cells, the smallest raw *P* value, and the smallest adjusted *P* or *q* value. Scalars that other analyses can link to are `InputCount`, `Discoveries`, `MinRawP`, `MinAdjustedP`, `Threshold`, `TotalInputCount`, and `TotalDiscoveries`.
  - **Multiple Comparisons** (`pvalue-stack-adjusted`): for each value, the row label, the 1-based row index, the competition rank, the raw *P* value, the adjusted *P* or *q* value, and `Discovery?`.
- **Diagnostic checks:** The checklist confirms that all included *P* values lie in $[0, 1]$, reports the discovery count at the chosen threshold and method, and lists any non-numeric text cells that were ignored.
- **Edge cases and limits:** The analysis rejects values outside $[0.0, 1.0]$, non-finite numbers, and pre-summarized subcolumns, and it requires `threshold` to lie strictly inside $(0.0, 1.0)$. Blank and excluded cells are skipped. Exact ties keep equal ranks, and the adjusted values stay monotone.
- **References and verification:**
  - References: Bonferroni (1936) & Dunn (1961); Holm (1979); Hochberg (1988); Hommel (1988); Wright (1992); Shaffer (1995); Sarkar & Chang (1997); Sarkar (1998); Šídák (1967); Holland & Copenhaver (1987); Benjamini & Hochberg (1995); Benjamini & Yekutieli (2001); Benjamini, Krieger & Yekutieli (2006).
  - Verified against: `R 4.6.1` (`p.adjust`) and `statsmodels 0.15.0` (`multipletests(method="fdr_tsbky")`) ([verification overview](../../evidence/overview.md)).

---

## Statistical power and sample size {#analysis-power-analysis}

Power analysis plans sample sizes ($n_1$, $n_2$, $N$) before a study, computes the power ($1 - \beta$) of a given design, or finds the smallest detectable effect. It also produces sensitivity grids and curves of power against $N$ for each supported design. It works with every [table archetype](../tables.md#table-archetypes), and it can take scalar inputs linked from an info sheet (see [Analysis Registry: `power-analysis`](../registry/tables.html#analysis-kind-power-analysis)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `power` (the preferred name), `power_analysis`, `stats.power`, or `power_sample_size`.
- **Options and defaults:**
  - `family`: `two_sample_unpaired_t` (default), `two_sample_paired_t`, `one_sample_t`, `one_way_anova`, `two_proportions`, `correlation`, `chi_square`, `simple_linear_regression`, or `log_rank_survival` (which uses the Schoenfeld 1983 and Freedman 1982 equations for survival sample size and power).
  - `solve_target`: `sample_size` (default), `power`, or `detectable_effect`.
  - `tail_mode`: `two_sided`, `one_sided_greater`, or `one_sided_less`. One-sided tests are not allowed for `one_way_anova` and `chi_square`, which have no direction.
  - `alpha` lies in $(0, 1)$ (default `0.05`). `target_power` lies in $(0, 1)$ and is used when solving for `sample_size` or `detectable_effect`. Further options are `sample_size`, `sample_size_group2`, and `allocation_ratio` ($k = n_2 / n_1 > 0$).
  - `effect`: either a standardized effect (`d`, `d_z`, `f`, `h`, `w`, `r`, `r_squared`, `f_squared`, or hazard ratio `HR` for `log_rank_survival`) or raw inputs (means and SD; proportions $p_1$ and $p_2$; or a regression slope with $\sigma_x$ and $\sigma_\varepsilon$).
  - Options for particular families:
    - `num_groups` ($\ge 2$, for ANOVA) and `chi_square_df`.
    - `two_proportions_mode`: `PooledNullUnpooledAlt`, `Unpooled`, or `CohensH`, with `continuity_correction`.
    - `correlation_method`: `FisherZ`, `FisherZWithTCrit`, `ExactTTransform`, or `ConditionalSlopeT`.
    - The optional `info_sheet_id`.
- **Reported outputs:**
  - **Summary** (`power-summary`): the family, solve target, tail mode, $\alpha$, target power, the standardized and raw effects, the integer sample sizes $n_1$, $n_2$, and $N_{\text{total}}$, and `achieved_power`. It also reports `continuous_n`, `power_at_continuous_n`, the denominator df (when applicable), the critical value, the noncentrality $\lambda$, implied quantities ($p_2$, Cohen's $h$, $R^2$), and for `log_rank_survival`, the survival power method, required events ($D$), and pooled event probability.
  - **Multiple Comparisons** (`power-sensitivity`): a sensitivity grid over $(\alpha, 1 - \beta, \text{effect})$.
  - **Curve Coordinates** (`power-curve`): coordinates of power against $N$, and an analyzable XY table that other analyses can use as input.
- **Diagnostic checks:** The checklist notes how much rounding `continuous_n` up to the integer `n_per_group` raises the power, whether the result rests on an exact or an asymptotic distribution, and any effect size outside its valid range.
- **Edge cases and limits:** The calculations use noncentral $t$, $F$, and $\chi^2$ distribution functions that stay accurate in the tails, with Brent–Dekker root finding. Solving for sample size fails when the effect is zero or when $p_1 = p_2$. `r_squared` must lie in $[0, 1)$, and proportions must lie in $[0, 1]$.
- **References and verification:**
  - References: Cohen (1988); Owen (1965) noncentral-$t$; Fleiss, Tytun & Ury (1980) & Fleiss, Levin & Paik (2003); Chow, Shao & Wang (2008); Fisher (1921).
  - Verified against: `R 4.6.1` (`power.t.test`, `power.prop.test`, `power.anova.test`) and exact noncentral distributions ([verification overview](../../evidence/overview.md)).
