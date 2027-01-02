# Column group comparisons

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

One-sample and two-group comparisons, one-way ANOVA, nested tests, Bland–Altman, ROC curves, Levene variance tests, *P*-value stacks, and statistical power — from the **Column** group in **Analyze › Analyze…**. For descriptive statistics, normality tests, outlier detection, and frequency distributions, see [Descriptive statistics & distributions](descriptive.md). Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Two-group and one-sample comparisons {#analysis-two-group-comparison}

### Overview & when to use

Use this analysis to compare two independent groups, two matched sets of observations, or a single group against a hypothetical location. Open it from **Analyze › Analyze…** under **Column**. It works with **Column** and **Multiple Variables** tables (splitting a response column by a two-level grouping factor).

Available test families include:

- **Parametric tests:** Welch's unequal-variance *t* (default for new unpaired comparisons), unpaired Student's *t* (pooled variance), paired *t*, and one-sample *t*.
- **Lognormal and ratio tests:** Lognormal unpaired *t*, lognormal Welch *t*, ratio paired *t*, and one-sample ratio *t*, which back-transform results automatically to geometric mean ratios $\exp(\Delta \bar{y}_{\ln})$ with confidence intervals.
- **Nonparametric tests:** Mann–Whitney *U*, Brunner–Munzel (asymptotic Student-*t* or Neubert & Brunner 2007 studentized permutation test), Wilcoxon matched-pairs signed-rank, paired sign test, two-sample Kolmogorov–Smirnov, and one-sample Wilcoxon signed-rank.

Optional statistical modules:

- **Effect sizes:** Cohen's $d_s$ and Hedges' $g_s$ (pooled SD standardiser), Glass's $\Delta$ (control-group SD, with noncentral-*t* CIs), and $R^2$ ($\eta^2$) for unpaired parametric tests; $d_z$ and $g_z$ (SD of paired differences) for paired *t* tests; rank-biserial $r$ and Cliff's $\delta$ for Mann–Whitney; rank-biserial $r$ for Wilcoxon; and stochastic superiority $\hat{p} = P(A < B) + \frac{1}{2}P(A = B)$ with CI for Brunner–Munzel.
- **TOST equivalence testing:** Two One-Sided Tests against raw or standardized equivalence bounds for unpaired, Welch, paired, and one-sample *t* tests.
- **Bootstrap confidence intervals:** Deterministic BCa or percentile bootstrap CIs on raw two-group observations for mean difference, median difference, Hedges' $g_s$ / $g_z$, and (unpaired) Cliff's $\delta$.
- **JZS Bayes factors:** Two-sided Jeffreys–Zellner–Siow Bayes factors ($\text{BF}_{10}$, $\text{BF}_{01}$, $\log_{10}(\text{BF}_{10})$) with Cauchy prior scale $r$ (default $\sqrt{2}/2$, presets $1$ and $\sqrt{2}$) and a robustness sweep across $r \in [0.1, 2.0]$ for one-sample, paired, and pooled unpaired Student *t* tests (including log-scale tests).

### Reported outputs & interpretation

- **Summary (effect-first layout):** Leads with the estimated effect—mean difference, geometric mean ratio, Hodges–Lehmann shift, or Brunner–Munzel stochastic superiority $\hat{p}$—together with its confidence interval and group summaries, followed by test statistics ($t, U, W, D_{\text{KS}}, S$), df, exact *P* value, equal-variance checks (*F* and median-centered Levene for unpaired tests), pairing correlation $r$ and *P* (for paired tests), and requested standardized effect sizes. For Brunner–Munzel, also reports placement variances $S_1^2, S_2^2$, $\text{SE}(\hat{p})$, and both permutation and asymptotic *P* values when permutation testing is enabled (applying the Neubert & Brunner 2007 zero-variance adjustment under complete separation).
- **Multi-column one-sample multiplicity:** When you run a one-sample *t*, one-sample ratio *t*, or one-sample Wilcoxon test across two or more columns, CurveBook applies **Holm–Bonferroni** FWER adjustment by default on new analyses, reporting raw and adjusted *P* (or FDR *q*) values alongside single-column marginal confidence intervals and family-size footnotes. Choose **None** if you want unadjusted *P* values; saved legacy files preserve their stored setting.
- **TOST Equivalence Test** (when enabled): Plain-language decision (`Equivalent`, `Not equivalent`, or `Inconclusive`), overall TOST *P* value ($\max(p_{\text{lower}}, p_{\text{upper}})$), both one-sided *t* statistics and *P* values, df, $(1 - 2\alpha)$ TOST CI, and raw/standardized bounds.
- **Bootstrap Confidence Intervals** (when enabled): Point estimates, bootstrap SEs, BCa or percentile CIs, resample count $B$, and seed.
- **Bayes Factor Robustness (BF vs r)** (when enabled): $\text{BF}_{10}$, $\text{BF}_{01}$, and $\log_{10}(\text{BF}_{10})$ across prior scales $r$. When $|\ln \text{BF}_{10}|$ exceeds double-precision range, $\log_{10}(\text{BF}_{10})$ remains exact and finite while the raw ratio shows `> 1e308 (10^...)`.

> [!NOTE]
> **Reading Bayes factors and prior scale $r$:** $\text{BF}_{10}$ is how many times more likely the observed data are under the alternative hypothesis ($H_1$: nonzero effect) than under the null ($H_0$: zero effect); $\text{BF}_{01} = 1 / \text{BF}_{10}$ expresses the reverse evidence in favor of $H_0$. Values near $1$ mean the data are inconclusive. Larger $r$ spreads prior weight onto larger standardized effects, which tends to lower $\text{BF}_{10}$ for small or moderate observed effects. Always report $r$ alongside $\text{BF}_{10}$ and check **Bayes Factor Robustness (BF vs r)** to see whether your conclusion holds across plausible prior scales.

See [Analysis Registry: `two-group-comparison`](../registry/tables.html#analysis-kind-two-group-comparison) for the complete table and linkable scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics & zero-variance guardrails:** Reports per-group Shapiro–Wilk normality, *F* and Levene equal-variance checks, pairing effectiveness (warning if $r \le 0$ or $|r| = 1$), achieved coverage of exact small-$n$ Hodges–Lehmann CIs, and non-positive values in ratio/lognormal tests. Constant (zero-variance) groups are flagged cleanly by name rather than failing silently or emitting `NaN`. If TOST or a Bayes factor cannot be evaluated (such as confidence $\le 50\%$ or zero standardizing SD), a warning is added while preserving the primary *t* test.
- **Pre-summarized subcolumns:** Unpaired, Welch, and one-sample *t* tests accept [pre-summarized subcolumns](../tables.md#subcolumn-modes) (including exact *F* test, TOST, and JZS Bayes factors for pooled/one-sample *t*); Levene and bootstrap CIs require raw replicates.
- **Exact rank & bootstrap budgets:** Exact Mann–Whitney permutation *P* values run up to $N = n_a + n_b \le 250$ (tied or untied) via the Streitberg–Röhmel shift algorithm before switching to the tie- and continuity-corrected normal approximation. Exact Wilcoxon signed-rank runs for small zero- and tie-free samples; Hodges–Lehmann switches to $O((m + n)\log(mn))$ when $m \cdot n > 40{,}000$. Bootstrap resampling requires $n \ge 2$ per group ($n \le 20{,}000$, $B \cdot n_{\text{total}} \le 10^8$) and omits degenerate resamples in a footnote (failing only if fewer than $\max(20, B/4)$ valid resamples remain). Incomplete paired rows are dropped listwise and recorded.

### Defaults {#two-group-defaults}

| Setting | Default |
|---|---|
| Unpaired comparison method | **Welch's *t* test** (`welch_t`) |
| Tail & direction | Two-sided (`two_tailed = true`, `alternative = two_sided`) |
| Standardized effect sizes | Enabled (`compute_effect_sizes = true`) |
| Multi-column one-sample multiplicity | **Holm–Bonferroni** (`holm_bonferroni`) on new analyses with $\ge 2$ columns (`none` on single column and legacy saved specs) |
| Trimmed-mean / Yuen settings | `trim_proportion = 0.20` (20% per tail), `paired_trimmed_estimand = within_pair_differences` |
| Optional modules | TOST equivalence off (no prefilled bounds), bootstrap CI off (defaults when enabled: `bca`, `2,000` resamples, seed `42`), JZS Bayes factor off (default prior scale $r = \sqrt{2}/2 \approx 0.7071$), Brunner–Munzel permutation off (`10,000` permutations when enabled) |

### References & verification

- **References:** Student (1908); Welch (1947); Satterthwaite (1946); Schuirmann (1987) & Lakens (2017) (TOST equivalence); Efron (1987), Efron & Tibshirani (1993) & DiCiccio & Efron (1996) (Percentile and BCa bootstrap); Rouder et al. (2009), Jeffreys (1961) & Ly, Verhagen & Wagenmakers (2016) (JZS Bayes factors); Mann & Whitney (1947); Streitberg & Röhmel (1986); Brunner & Munzel (2000) & Neubert & Brunner (2007); Wilcoxon (1945); Pratt (1959); Hodges & Lehmann (1963); Smirnov (1948) & Hodges (1958); Dixon & Mood (1946); Cohen (1988), Hedges (1981) & Steiger & Fouladi (1997); Cliff (1993) & Wendt (1972) / Kerby (2014); Levene (1960) & Brown & Forsythe (1974a); Holm (1979).
- **Verification:** Verified against R, SciPy, 30-digit mpmath log-space JZS integrals and exact BCa formulas, and published exact rank benchmarks ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `t_test` or `welch_t` (Welch's *t*, default), `unpaired_t` / `unpaired_t_test` / `student_t` (pooled Student's *t*), `paired_t`, `ratio_paired_t`, `one_sample_ratio_t`, `lognormal_unpaired_t`, `lognormal_welch_t`, `yuen_t`, `paired_yuen_t`, `shift_function`, `mann_whitney`, `brunner_munzel`, `wilcoxon`, `wilcoxon_matched_pairs`, `kolmogorov_smirnov`, `ks`, `ks_two_sample`, `paired_sign_test`, `sign_test`, `one_sample_t`, or `one_sample_wilcoxon`.
- **Key options:** `two_tailed` (default `true`), `alternative` (`two_sided`, `greater`, `less`), `permutation_p`, `permutation_count` (`100..=100_000`, default `10_000`), `permutation_seed`, `compute_effect_sizes` (default `true`), `multiplicity` (defaults to `holm_bonferroni` for new multi-column one-sample tests), `mv_group_column`, `mv_response_column`, `hypothetical`, `equivalence` (`{ "lower", "upper", "unit": "raw" | "standardized", "reason": "<optional>" }`), `bootstrap_ci`, and `bayes_factor` (`true` or `{ "prior_scale_r": 0.7071 }`).
- **Full wire schema:** See [Analysis Registry: `two-group-comparison`](../registry/tables.html#analysis-kind-two-group-comparison) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## One-way ANOVA and nonparametric equivalents {#analysis-one-way-anova}

### Overview & when to use

Use this analysis to compare $k \ge 2$ groups, either across independent columns or matched by subject rows, with optional post-hoc multiple comparisons, linear trend tests, and Piepho compact letter displays (CLD). Open it from **Analyze › Analyze…** under **Column**. It works with **Column** and **Multiple Variables** tables.

Available models include:

- **Independent groups:** Welch's one-way ANOVA (default omnibus test for new independent-group analyses, paired with **Games–Howell** all-pairs follow-ups by default), ordinary equal-variance one-way ANOVA (defaulting to **Tukey–Kramer** follow-ups), combined Brown–Forsythe and Welch ANOVA (automation only), lognormal Welch or ordinary ANOVA, trimmed-means ANOVA (defaulting to **Holm–Bonferroni** follow-ups), and Kruskal–Wallis rank-sum test (defaulting to **Dunn** follow-ups).
- **Repeated measures (matched rows):** Repeated-measures ANOVA with **Greenhouse–Geisser** sphericity correction enabled by default (`geisser_greenhouse: true`) and **Tukey–Kramer** all-pairs follow-ups, REML mixed-effects models (automatic when cells are missing, with Kenward–Roger or Satterthwaite df and compound-symmetry, unstructured, or AR(1) residual covariance), lognormal repeated-measures ANOVA, and Friedman's rank test (defaulting to **Dunn** follow-ups).

Post-hoc multiplicity methods are listed in [Statistical analyses reference](../analyses.md).

### Reported outputs & interpretation

- **ANOVA Table:** Treatment, residual, and total SS, df, and MS; test statistic ($F$, Welch $W$, Brown–Forsythe $F^*$, Kruskal–Wallis $H$, or Friedman $\chi^2_F$); *P* value; and optional effect sizes ($\eta^2$ with noncentral-*F* CI, $\omega^2 \ge 0$, Cohen's $f$ for equal-variance ANOVA, or $\varepsilon^2$ and Kendall's $W$ for rank tests). For Welch unequal-variance ANOVA, incompatible equal-variance effect sizes ($\eta^2, \omega^2$) are omitted with an explanatory footnote rather than reporting misleading pooled-variance indices.
- **Diagnostics:** Bartlett's and Brown–Forsythe variance tests (unpaired ANOVA) or Mauchly's $W$ and Greenhouse–Geisser $\hat{\varepsilon}$ / Huynh–Feldt $\tilde{\varepsilon}$ sphericity estimates (repeated measures). Non-rejecting ANOVA assumption checks stay in the **Interpret Result** pane rather than crowding the top of the result sheet, while warnings stay prominent.
- **Parameters and CIs** and **Covariance Matrix:** REML variance components (including AR(1) $\sigma^2$, lag-1 $\rho$, log-likelihood, AIC, BIC) and estimated residual covariance/correlation matrices.
- **Multiple Comparisons:** Pairwise mean or rank differences, SEs, raw and adjusted *P* or *q* values, simultaneous CIs (omitted for step-down procedures like Holm, Holm–Šídák, Newman–Keuls, and Duncan, where simultaneous CIs are not defined; Duncan's test uses protection levels $\alpha_p = 1 - (1 - \alpha)^{p - 1}$ and does not guarantee strong FWER control for $k > 2$), and CLD letter groups.

See [Analysis Registry: `one-way-anova`](../registry/tables.html#analysis-kind-one-way-anova) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Reports per-group Shapiro–Wilk normality, homogeneity of variance, sphericity (warning when $\hat{\varepsilon} < 0.75$), REML boundary or search-limit flags, AR(1) even-lag sign-unidentifiability (reporting $|\rho|$ and $\rho^2$), and listwise-dropped rows in non-REML repeated measures and Friedman's test.
- **Pre-summarized subcolumns:** Ordinary ANOVA and Brown–Forsythe/Welch ANOVA accept [pre-summarized subcolumns](../tables.md#subcolumn-modes) (normality and Levene checks are omitted).
- **Missing data & covariance fallbacks:** REML handles missing cells automatically; collinear or degenerate unstructured covariance falls back to compound symmetry with a note, and AR(1) drops all-missing timepoints. Friedman's test drops incomplete rows listwise.
- **Exact Kruskal–Wallis:** Evaluates exact conditional permutation *P* values for small samples ($k = 2$ up to $N \le 250$; $k = 3$ up to $N \le 25$; $k \ge 4$ within bounded meet-in-the-middle splits, with or without ties) before switching to the tie-corrected $\chi^2(k - 1)$ approximation.

### Defaults {#one-way-anova-defaults}

| Setting | Default |
|---|---|
| Independent-groups omnibus & follow-up | **Welch's ANOVA** (`welch_anova`) with **Games–Howell** all pairs (or **Holm-adjusted Welch** vs. control) |
| Equal-variance omnibus & follow-up | Ordinary ANOVA with **Tukey–Kramer** all pairs (or **Dunnett** vs. control) |
| Repeated-measures omnibus & follow-up | **Greenhouse–Geisser** sphericity correction (`geisser_greenhouse = true`) with **Tukey–Kramer** |
| Nonparametric & trimmed follow-up | **Dunn** (Kruskal–Wallis and Friedman); **Holm–Bonferroni** (trimmed-means ANOVA, 20% trim per tail) |
| REML mixed-effects (when enabled or missing cells) | `df_method = kenward_roger`, `residual_covariance = compound_symmetry` |
| Effect sizes & threshold | `compute_effect_sizes = true` (omitted on Welch ANOVA with footnote), multiplicity threshold `0.05` |

### References & verification

- **References:** Zar (2010); Welch (1951); Levene (1960) & Brown & Forsythe (1974a,b); Steiger (2004); Mauchly (1940); Greenhouse & Geisser (1959); Huynh & Feldt (1976); Patterson & Thompson (1971); Wolfinger (1993); Pinheiro & Bates (1996, 2000); Kenward & Roger (1997); Fai & Cornelius (1996); Kruskal & Wallis (1952); Iman, Quade & Alexander (1975); Streitberg & Röhmel (1986); Baglivo, Olivier & Pagano (1992); Meyer & Seaman (2013); Friedman (1937); Holm (1979); Duncan (1955); Tukey (1949/1953) & Kramer (1956); Newman (1939) & Keuls (1952); Dunnett (1955, 1980); Games & Howell (1976); Tamhane (1979); Dunn (1964); Piepho (2004).
- **Verification:** Verified against NIST StRD ANOVA benchmarks and R (`stats`, `nlme`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `one_way_anova` or `anova` (default: Welch's ANOVA with Games–Howell), `welch_anova`, `ordinary_one_way_anova` / `ordinary_anova` (equal-variance ANOVA with Tukey–Kramer), `brown_forsythe`, `rm_one_way_anova` / `repeated_measures_anova` (`geisser_greenhouse` defaults to `true`), `lognormal_one_way_anova`, `lognormal_welch_anova`, `lognormal_rm_anova`, `trimmed_means_anova`, `kruskal_wallis`, or `friedman`. Without `kind`, a table marked as matched gets the repeated-measures test. A named test always runs as named, with a warning if it treats the columns of a matched table as independent groups.
- **Key options:** `geisser_greenhouse` (default `true` for one-way repeated measures), `mixed_effects_reml` (default `false`), `df_method` (`kenward_roger`, `satterthwaite`), `residual_covariance` (`compound_symmetry`, `unstructured`, `ar1`), `compute_effect_sizes` (default `true`), `multiplicity` (defaults per omnibus method; see [Statistical analyses reference](../analyses.md#multiple-comparisons)), `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`.
- **Full wire schema:** See [Analysis Registry: `one-way-anova`](../registry/tables.html#analysis-kind-one-way-anova) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Nested *t*-test and nested one-way ANOVA {#analysis-nested-comparison}

### Overview & when to use

Use nested comparisons when technical replicates are clustered inside biological units (subclusters) within treatment groups. Fitting a hierarchical REML mixed-effects model separates between-subcluster variance from within-subcluster technical variance, preventing pseudoreplication. Open it from **Analyze › Analyze…** under **Column**. It works only with **Nested** tables.

For two groups, run a nested *t* test ($t = \sqrt{F}$ with the sign of the difference); for $k \ge 3$ groups, run a nested one-way ANOVA with Kenward–Roger (default) or Satterthwaite denominator degrees of freedom and optional post-hoc comparisons (see [Statistical analyses reference](../analyses.md)).

### Reported outputs & interpretation

- **ANOVA Table:** SS, df, MS, $F$, and *P* values for treatment groups, subclusters within groups, and technical residual error.
- **Nested *t*-Test Summary** (two-group mode): Mean difference, SE, signed $t$, denominator df, *P* value, and confidence interval.
- **Parameters and CIs:** REML variance components $\hat{\sigma}^2_{\text{subcluster}}$ and $\hat{\sigma}^2_{\text{error}}$, SDs, percent of total variance, both Kenward–Roger and Satterthwaite denominator df, and the subcluster intraclass correlation coefficient (ICC).
- **Multiple Comparisons** ($k \ge 3$): Pairwise contrasts using REML GLS group means, REML covariance contrast SEs, and per-contrast Kenward–Roger or Satterthwaite df.

See [Analysis Registry: `nested-comparison`](../registry/tables.html#analysis-kind-nested-comparison) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Clustering & boundaries:** The checklist reports the subcluster ICC (informational when $\text{ICC} > 0.05$, noting minimal clustering when $\text{ICC} \le 0.05$) and flags REML variance components that hit a zero or search boundary.
- **Unbalanced designs:** REML models unequal technical replicate counts per subcluster and unequal subcluster counts per group directly without unweighted pooling. Non-numeric and excluded cells are ignored.

### Defaults {#nested-defaults}

| Setting | Default |
|---|---|
| Mode | Nested one-way ANOVA (`two_group_t_test = false`; set `true` for 2-group nested *t*-test) |
| Denominator df | **Kenward–Roger** (`kenward_roger`) |
| Post-hoc comparisons ($k \ge 3$) | **None** (threshold `0.05` when enabled) |

### References & verification

- **References:** Zar (2010); Satterthwaite (1946); Kenward & Roger (1997).
- **Verification:** Verified against R REML, Kenward–Roger, and hierarchical group-mean variance benchmarks ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `nested_anova` (preferred), `nested_t`, or `nested`.
- **Key options:** `two_group_t_test` (default `false`; requires exactly 2 groups when `true`), `df_method` (`kenward_roger`, `satterthwaite`), `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`.
- **Full wire schema:** See [Analysis Registry: `nested-comparison`](../registry/tables.html#analysis-kind-nested-comparison) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Bland–Altman method comparison {#analysis-bland-altman}

### Overview & when to use

Use Bland–Altman analysis to assess agreement between two quantitative assays measured on the same subjects. Open it from **Analyze › Analyze…** under **Column**. It plots each difference ($A - B$, or percent difference $100 \cdot (A - B)/((A + B)/2)$) against the pair average $(A + B)/2$ and reports the mean bias and limits of agreement, $\text{LoA} = \text{bias} \pm z_{1-\alpha/2} \cdot \text{SD}_{\text{diff}}$.

It works with **Column**, **XY**, and **Multiple Variables** tables. On XY tables with one *Y* dataset, it compares *X* against *Y* automatically; with multiple *Y* datasets, it compares the two selected *Y* datasets unless configured to compare *X* vs. *Y*.

### Reported outputs & interpretation

- **Summary:** Number of pairs $n$, mean bias with SE and *t*-based CI, SD of differences, and lower and upper limits of agreement with Bland–Altman (1999) *t*-based CIs.
- **Residuals:** Paired `(average, difference)` coordinates for plotting.

See [Analysis Registry: `bland-altman`](../registry/tables.html#analysis-kind-bland-altman) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Sample size & assumptions:** The checklist checks whether $n \ge 10$ (warning below 10), notes normality and constant-variance assumptions for differences, and counts skipped incomplete pairs or ignored text cells.
- **Percent difference & raw data:** Percent-difference mode requires strictly positive measurements ($A > 0, B > 0$). Pre-summarized tables are rejected because matched subject pairs are required.

### Defaults {#bland-altman-defaults}

| Setting | Default |
|---|---|
| Compared columns | `column_a = 0`, `column_b = 1` (on XY with 1 *Y* dataset, compares *X* vs. *Y* automatically; `xy_y_column` defaults to `0` in *X* vs. *Y* mode) |
| Difference scale | Absolute differences $A - B$ (`percent_difference = false`) |

### References & verification

- **References:** Bland & Altman (1986, 1999).
- **Verification:** Verified against R and Bland & Altman (1986, Table 1) ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `bland_altman` (preferred) or `stats.bland_altman`.
- **Key options:** `column_a` (default `0`), `column_b` (default `1`), `percent_difference` (default `false`), `xy_compare_x_vs_y` (optional boolean for XY tables; `true` locks comparison to *X* against *Y*, `false` compares *Y* columns), and `xy_y_column` (optional 0-based *Y* dataset index compared against *X* when `xy_compare_x_vs_y` is `true`; defaults to `0`).
- **Full wire schema:** See [Analysis Registry: `bland-altman`](../registry/tables.html#analysis-kind-bland-altman) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## ROC curve analysis {#analysis-roc-curve}

### Overview & when to use

Use ROC curve analysis to evaluate the diagnostic discrimination of a continuous marker between negative controls and positive cases. Open it from **Analyze › Analyze…** under **Column**. It computes the empirical trapezoidal area under the curve (AUC), standard error, confidence interval, *P* value against $\text{AUC} = 0.5$, an optional pre-specified cutpoint evaluation, a data-driven exploratory cutpoint maximizing Youden's $J$ (subject to in-sample optimism bias; Ewald 2006), and a full threshold table. It works with **Column** and **Multiple Variables** tables.

Choose DeLong's nonparametric structural-components variance (default), Hanley–McNeil's exponential approximation, or Newcombe's Method 5 score-type confidence interval and score test.

### Reported outputs & interpretation

- **Summary:** AUC, SE, confidence interval, *P* value against $\text{AUC} = 0.5$, pre-specified cutpoint metrics (when supplied), and the data-driven exploratory Youden's $J$ cutpoint ($J = \text{Sens} + \text{Spec} - 1$) with sensitivity and specificity (labeled exploratory due to optimism bias).
- **Curve Coordinates:** Threshold table (Cutoff, Sensitivity, Specificity, $1 - \text{Specificity}$, Youden's $J$, PPV, NPV, LR+) and ROC curve coordinates for plotting.

See [Analysis Registry: `roc-curve`](../registry/tables.html#analysis-kind-roc-curve) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Direction & separation:** The checklist reports group sizes and flags $\text{AUC} < 0.5$ (higher values are assumed to indicate cases). Under DeLong or Hanley–McNeil, complete separation ($\text{SE} = 0$) or small groups trigger a warning and use a boundary-aware Wilson score CI with a Mann–Whitney *U* *P* value. Newcombe handles $\text{AUC} = 1$ natively.
- **Ties & minimum sizes:** Ties use midpoint ranks; LR+ is blank when specificity equals 1. DeLong requires at least 2 observations per group; Hanley–McNeil and Newcombe accept single-subject groups ($n \ge 1$).

### Defaults {#roc-defaults}

| Setting | Default |
|---|---|
| AUC SE & CI estimator | **DeLong** nonparametric variance (`ci_method = de_long`) |
| Pre-specified cutpoint | Unset (`prespecified_cutpoint` omitted); data-driven Youden's $J$ is labeled exploratory |

### References & verification

- **References:** DeLong, DeLong & Clarke-Pearson (1988); Hanley & McNeil (1982); Newcombe (2006); Youden (1950); Ewald (2006).
- **Verification:** Verified against R and published DeLong, Hanley–McNeil, and Newcombe benchmarks ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `roc`.
- **Key options:** `ci_method` (`de_long` default, `hanley_mc_neil`, or `newcombe`) and optional `prespecified_cutpoint`.
- **Full wire schema:** See [Analysis Registry: `roc-curve`](../registry/tables.html#analysis-kind-roc-curve) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Levene / Brown–Forsythe variance test {#analysis-levene-test}

### Overview & when to use

Use this analysis to test whether two or more groups have equal population variances. Open it from **Analyze › Analyze…** under **Column**. Median centering (the Brown–Forsythe test, default) is robust to skewed distributions; mean centering runs Levene's original test. It works with **Column** (raw replicates) and **Multiple Variables** tables. A non-rejecting variance test does not confirm equal variances and should not be used as a preliminary pretest to choose between Student's *t* and Welch's *t* (Welch's *t* and Welch's ANOVA are CurveBook's unpaired defaults).

### Reported outputs & interpretation

- **Summary:** Method, center type, group count $k$, total $N$, $F$, numerator and denominator df ($k - 1$, $N - k$), and numeric *P* value.
- **Descriptive Summary:** Per-group $n$, center, mean absolute deviation, and SD.

See [Analysis Registry: `levene-test`](../registry/tables.html#analysis-kind-levene-test) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Reports the variance-test result without confirming equal variances, warns when any group has fewer than 5 values, notes skewness sensitivity under mean centering, and lists excluded or ignored cells.
- **Sample-size & variance limits:** Requires at least 2 groups, $n \ge 2$ per group, and raw (not pre-summarized) replicates. If absolute deviations have zero within-group spread (such as constant groups or all groups of size 2), the analysis returns a zero-variance error instead of an undefined $F$.

### Defaults {#levene-defaults}

| Setting | Default |
|---|---|
| Deviation center | Group **median** (Brown–Forsythe variant; `center = median`) |

### References & verification

- **References:** Levene (1960); Brown & Forsythe (1974a); Zar (2010, ch. 10).
- **Verification:** Verified against SciPy (`scipy.stats.levene`) and R (`anova(lm(|x - c| ~ g))`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `levene` (preferred), `levene_test`, `stats.levene`, `levene_median`, `brown_forsythe_variance`, `brown_forsythe_levene`, `variance_homogeneity`, `equal_variance_test` (median-centered), or `levene_mean` (mean-centered).
- **Key options:** `center` (`median` default, `mean`) and `selected_data_sets`.
- **Full wire schema:** See [Analysis Registry: `levene-test`](../registry/tables.html#analysis-kind-levene-test) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Analyze a stack of *P* values {#analysis-p-value-stack}

### Overview & when to use

Use this analysis when you already have one or more columns of raw *P* values ($p \in [0, 1]$) from prior hypothesis tests and want to control family-wise error rate (FWER) or false discovery rate (FDR) across each column. Open it from **Analyze › Analyze…** under **Column**. It works with **Column**, **XY**, **Grouped**, and **Multiple Variables** tables.

All supported FWER and FDR procedures are listed in [Statistical analyses reference](../analyses.md) (default: Benjamini–Hochberg FDR at $Q = 0.05$). Hochberg, Hommel, Šídák, Holm–Šídák, Benjamini–Hochberg, and two-stage Benjamini–Krieger–Yekutieli assume independent or positively dependent tests; Bonferroni, Holm–Bonferroni, and Benjamini–Yekutieli allow arbitrary dependence.

### Reported outputs & interpretation

- **Summary:** Method, error-rate family (FWER or FDR), threshold ($\alpha$ or $Q$), valid *P*-value count $m$, discovery and non-discovery counts, discovery fraction, skipped cell count, and smallest raw and adjusted *P*/*q* values.
- **Multiple Comparisons:** Original row order showing row label, 1-based row index, competition rank, raw *P* value, adjusted *P* or *q* value, and `Discovery?` flag.

See [Analysis Registry: `p-value-stack`](../registry/tables.html#analysis-kind-p-value-stack) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Confirms all included *P* values lie in $[0, 1]$, reports discovery counts at the chosen threshold, and lists ignored non-numeric cells.
- **Validation & ties:** Rejects values outside $[0, 1]$, non-finite numbers, thresholds outside $(0, 1)$, and pre-summarized subcolumns. Blank and excluded cells are skipped; exact ties keep equal ranks and adjusted values remain monotone.

### Defaults {#p-value-stack-defaults}

| Setting | Default |
|---|---|
| Adjustment procedure | **Benjamini–Hochberg FDR** (`benjamini_hochberg_fdr`) |
| Threshold ($Q$ or $\alpha$) | `0.05` |

### References & verification

- **References:** Bonferroni (1936) & Dunn (1961); Holm (1979); Hochberg (1988); Hommel (1988); Wright (1992); Shaffer (1995); Sarkar & Chang (1997); Sarkar (1998); Šídák (1967); Holland & Copenhaver (1987); Benjamini & Hochberg (1995); Benjamini & Yekutieli (2001); Benjamini, Krieger & Yekutieli (2006).
- **Verification:** Verified against R (`p.adjust`) and statsmodels (`multipletests`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.pvalueStack` with `kind` set to `pvalue_stack` (preferred), `stats.pvalue_stack`, `p_value_stack`, `pvalues`, `pvaluestack`, or `stats.pvaluestack`.
- **Key options:** `method` (default `benjamini_hochberg_fdr`; see [Statistical analyses reference](../analyses.md)), `threshold` in $(0.0, 1.0)$ (default `0.05`), and optional 0-based `column` index when `selected_data_sets` is omitted.
- **Full wire schema:** See [Analysis Registry: `p-value-stack`](../registry/tables.html#analysis-kind-p-value-stack) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Statistical power and sample size {#analysis-power-analysis}

### Overview & when to use

Use power analysis prospectively to plan sample sizes ($n_1, n_2, N$) before a study, calculate design power ($1 - \beta$) for a fixed planned design, or determine the minimum detectable effect size. Power analysis is strictly for prospective planning—never for post-hoc power on an observed effect from a finished study; interpret completed studies with confidence intervals or TOST equivalence tests instead. Open it from **Analyze › Analyze…** under **Column**. It works with every [table archetype](../tables.md#table-archetypes) and can link scalar inputs from an info sheet.

Supported design families are unpaired two-sample *t*, paired *t*, one-sample *t*, one-way ANOVA ($k \ge 2$ groups), two proportions (pooled-null/unpooled-alternative, unpooled, or Cohen's $h$, with optional continuity correction), correlation (Fisher *z*, Fisher *z* with *t* critical value, exact *t* transform, or conditional-slope *t*), chi-square ($\text{df}$), simple linear regression, and log-rank survival (Schoenfeld 1983 and Freedman 1982). Effects can be entered as standardized values ($d, d_z, f, h, w, r, R^2, f^2$, or hazard ratio) or raw inputs (means and SD, proportions $p_1, p_2$, or slope with $\sigma_x, \sigma_\varepsilon$). The interactive Power & Sample Size wizard starts with a blank effect size (preserving methodological defaults $\alpha = 0.05$ and $80\%$ power), prompts for an expected effect size before calculating, and clears the effect whenever switching to a family with a different effect measure.

### Reported outputs & interpretation

- **Summary:** Design family, solve target, tail mode, $\alpha$, target power and design power at rounded $n$, standardized and raw effects, integer sample sizes ($n_1, n_2, N_{\text{total}}$), continuous sample size and power, denominator df, critical value, noncentrality $\lambda$, implied quantities ($p_2$, Cohen's $h$, $R^2$), and—for log-rank survival—the method, required events $D$, and pooled event probability.
- **Multiple Comparisons:** Sensitivity grid over $(\alpha, 1 - \beta, \text{effect})$.
- **Curve Coordinates:** Power-versus-$N$ curve coordinates and an analyzable XY table for plotting.

See [Analysis Registry: `power-analysis`](../registry/tables.html#analysis-kind-power-analysis) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Rounding & exactness:** Sample sizes are rounded up to whole subjects, so power at rounded $n$ is usually slightly above the target. The summary reports both values and the continuous $n$. The checklist states which distribution or approximation was used.
- **Numerical & input limits:** Uses tail-accurate noncentral $t$, $F$, and $\chi^2$ distributions with Brent–Dekker root finding. One-sided tests are disallowed for one-way ANOVA and chi-square. Solving for sample size fails when the effect is zero or $p_1 = p_2$. $R^2$ must lie in $[0, 1)$ and proportions in $[0, 1]$.

### Defaults {#power-defaults}

| Setting | Default |
|---|---|
| Design family & solve target | Unpaired two-sample *t* (`two_sample_unpaired_t`), solving for `sample_size` |
| Tail mode, $\alpha$, & target power | Two-sided (`two_sided`), $\alpha = 0.05$, `target_power = 0.80` (80%) |
| Effect size in interactive wizard | Blank (must be supplied from external expectations; never derived from a result's observed effect) |

### References & verification

- **References:** Cohen (1988); Owen (1965) noncentral-$t$; Fleiss, Tytun & Ury (1980) & Fleiss, Levin & Paik (2003); Chow, Shao & Wang (2008); Fisher (1921); Schoenfeld (1983); Freedman (1982).
- **Verification:** Verified against R (`power.t.test`, `power.prop.test`, `power.anova.test`) and exact noncentral distribution benchmarks ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `power` (preferred), `power_analysis`, `stats.power`, or `power_sample_size`.
- **Key options:** `family` (`two_sample_unpaired_t` default, `two_sample_paired_t`, `one_sample_t`, `one_way_anova`, `two_proportions`, `correlation`, `chi_square`, `simple_linear_regression`, `log_rank_survival`), `solve_target` (`sample_size` default, `power`, `detectable_effect`), `tail_mode` (`two_sided`, `one_sided_greater`, `one_sided_less`), `alpha` (default `0.05`), `target_power`, `sample_size`, `sample_size_group2`, `allocation_ratio`, `effect`, `num_groups`, `chi_square_df`, `two_proportions_mode`, `continuity_correction`, `correlation_method`, and `info_sheet_id`.
- **Full wire schema:** See [Analysis Registry: `power-analysis`](../registry/tables.html#analysis-kind-power-analysis) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
