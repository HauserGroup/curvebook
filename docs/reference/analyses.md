# Statistical analyses reference

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

This reference covers every statistical analysis and data transform in CurveBook: methods, reported outputs, assumption checks, edge cases, and peer-reviewed citations. For an interactive walkthrough of running an analysis and viewing its live graph, start with [Your first curve fit](desktop-gui.md).

Analyses are organized into focused category pages matching the **Analyze › Analyze…** dialog. Compact tables of archetype compatibility and automation parameters live in the [Analysis Kinds Registry](registry/tables.html#analysis-kinds), [Table Types](tables.md#table-archetypes), and the [CLI and MCP command registry](registry/commands.html).

## Categories

- **[Data transforms & simulations](analyses/transforms.md):** [Math, baseline, normalization, transpose & prune](analyses/transforms.md#analysis-transform), [Row statistics](analyses/transforms.md#analysis-row-statistics), [Fraction of total](analyses/transforms.md#analysis-fraction-of-total), [Monte Carlo simulation](analyses/transforms.md#analysis-monte-carlo-simulation).
- **[Descriptive statistics & distributions](analyses/descriptive.md):** [Descriptive statistics & normality](analyses/descriptive.md#analysis-descriptive-stats), [Outlier detection](analyses/descriptive.md#analysis-outlier-detection), [Frequency distribution](analyses/descriptive.md#analysis-frequency-distribution).
- **[Column group comparisons](analyses/column.md):** [Two-group & one-sample tests](analyses/column.md#analysis-two-group-comparison), [One-way ANOVA & nonparametric equivalents](analyses/column.md#analysis-one-way-anova), [Nested *t*-test & ANOVA](analyses/column.md#analysis-nested-comparison), [Bland–Altman](analyses/column.md#analysis-bland-altman), [ROC curves](analyses/column.md#analysis-roc-curve), [Levene / Brown–Forsythe variance test](analyses/column.md#analysis-levene-test), [*P*-value stack](analyses/column.md#analysis-p-value-stack), [Power & sample size](analyses/column.md#analysis-power-analysis).
- **[Grouped & multifactor analyses](analyses/grouped.md):** [Two-way, three-way & multifactor ANOVA / REML](analyses/grouped.md#analysis-factorial-anova), [Multiple row-wise *t*-tests & nonparametric tests](analyses/grouped.md#analysis-multiple-row-t-tests).
- **[XY regression, curves & calibration](analyses/xy-regression.md):** [Simple & Deming linear regression](analyses/xy-regression.md#analysis-linear-regression), [Nonlinear regression & custom equations](analyses/xy-regression.md#analysis-nonlinear-regression), [Simple logistic regression](analyses/xy-regression.md#analysis-simple-logistic-regression), [Passing–Bablok regression](analyses/xy-regression.md#analysis-passing-bablok), [Fit spline / LOWESS curve](analyses/xy-regression.md#analysis-fit-spline-lowess), [Area under the curve (AUC)](analyses/xy-regression.md#analysis-area-under-curve), [Curve calculus](analyses/xy-regression.md#analysis-curve-calculus).
- **[Survival & competing-risks analyses](analyses/survival.md):** [Kaplan–Meier & Cox proportional hazards](analyses/survival.md#analysis-survival), [Competing-risks cumulative incidence & Gray's test](analyses/survival.md#analysis-competing-risks).
- **[Contingency, proportions & stratified tables](analyses/contingency.md):** [Contingency, proportions, odds/risk ratios & agreement](analyses/contingency.md#analysis-contingency), [Stratified 2 × 2 × K Cochran–Mantel–Haenszel test](analyses/contingency.md#analysis-cochran-mantel-haenszel).
- **[Multivariate, GLM & covariance models](analyses/multivariate.md):** [Generalized linear models (GLM)](analyses/multivariate.md#analysis-generalized-linear-model), [PCA, PCR, correlation, clustering & MICE](analyses/multivariate.md#analysis-multivariate), [ANCOVA](analyses/multivariate.md#analysis-ancova), [One-way MANOVA](analyses/multivariate.md#analysis-manova).

---

## Shared settings and execution

> [!NOTE]
> CurveBook's diagnostic checklists report assumption metrics, sample-size limits, convergence status, and missing-data notes as facts. They never rank tests, recommend a different procedure, or transform your data automatically (see [Interpreting results](interpreting-results.md)).

- **Confidence level and *P*-value formatting:** Every analysis stores a confidence level (default 95%; accepted range 1%–99.99% in commands so a fraction such as `0.95` is not mistaken for a percentage) and a *P*-value reporting style (see [Number and *P*-value formatting](concepts.md#number-and-pvalue-formatting)).
- **Dataset selection and exclusions:** By default, an analysis includes every compatible column in the source table unless you select a subset. Excluded cells are always omitted before computation ([Cell exclusions](concepts.md#cell-exclusions)).
- **Running and updating analyses:** Run analyses from **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`), modify parameters with **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`), retarget data with **Analyze › Change Data Analyzed…**, or recalculate all pending sheets with **Analyze › Recalculate All**. For CLI and MCP parameter keys and error codes, see the [CLI and MCP command registry](registry/commands.html) and [Engine error codes](registry/tables.html#error-codes).

### Multiple-comparison procedures {#multiple-comparisons}

Analyses that support post-hoc or family-wise adjustments offer the following procedures (see the [Analysis Kinds Registry](registry/tables.html) for automation keys):

| Family | Procedures | Threshold meaning |
|---|---|---|
| **Unadjusted / omnibus** | None, Fisher's LSD, Test for linear trend | Significance level $\alpha$ (default 0.05) |
| **FWER — equal variance** | Tukey HSD, Dunnett (treatment vs. control), Šidák, Bonferroni, Holm–Bonferroni, Hochberg, Hommel, Holm–Šidák, Scheffé, Newman–Keuls*, Duncan* | Family-wise $\alpha$ (default 0.05) |
| **FWER — unequal variance** | Dunnett's T3, Games–Howell, Tamhane's T2 | Family-wise $\alpha$ (default 0.05) |
| **Nonparametric rank-sum** | Dunn's rank-sum test | Family-wise $\alpha$ (default 0.05) |
| **False discovery rate (FDR)** | Benjamini–Hochberg, Benjamini–Yekutieli, Two-stage Benjamini–Krieger–Yekutieli (BKY) | False discovery rate $Q$ (default 0.05) |

\* Newman–Keuls ($k > 3$) and Duncan ($k > 2$) do not guarantee strong FWER control.

Default multiplicity procedure by analysis:

- **One-way ANOVA:** defaults by omnibus method—**Games–Howell** for Welch unequal-variance methods, **Tukey–Kramer** (Tukey HSD) for equal-variance ordinary and repeated-measures ANOVA for all pairs (or **Holm-adjusted Welch** / **Dunnett** vs. control), **Dunn** for Kruskal–Wallis and Friedman rank tests, and **Holm–Bonferroni** for trimmed-means ANOVA.
- **Multi-column one-sample tests** (one-sample *t*, ratio *t*, Wilcoxon) and **Kaplan–Meier survival ($\ge 3$ cohorts):** default to **Holm–Bonferroni** FWER control on new analyses (single-column one-sample and 1–2 cohort survival remain unadjusted).
- **Multiple row-wise tests** (and ***P*-value stacks**): default to **Benjamini–Hochberg** FDR ($Q = 0.05$).
- **Factorial ANOVA, nested ANOVA, and ANCOVA:** run no post-hoc follow-ups by default (**None**), because the comparison family depends on the scientific question. When you opt in to post-hoc comparisons on a two-way or factorial ANOVA, CurveBook starts with **Holm–Bonferroni** across the chosen factor's comparison family (`two_factor_families`), with **Tukey HSD**, **Dunnett**, and **Holm–Šídák** one choice away.

Comparison-family rules:

- **Treatment vs. control:** Selecting a control group restricts comparisons to the $k - 1$ pairs against that control for Dunnett, Bonferroni, Holm–Bonferroni, Hochberg, Hommel, Šidák, Holm–Šidák, Scheffé, Dunn, Fisher's LSD, Dunnett's T3, Tamhane's T2, and the three FDR procedures.
- **Planned pairs:** Selecting an explicit list of $m$ pairs (mutually exclusive with a control group and with Dunnett) restricts the adjustment to those $m$ pairs for Bonferroni, Holm–Bonferroni, Hochberg, Hommel, Šidák, Holm–Šidák, Scheffé, Dunn, Fisher's LSD, Dunnett's T3, Tamhane's T2, and the three FDR procedures.
- **Scheffé's procedure:** Uses the simultaneous critical factor $\sqrt{(k - 1) F_{\alpha,\, k-1,\, \nu_{\text{err}}}}$, adjusted $P = P(F_{k-1,\, \nu_{\text{err}}} \ge t^2 / (k - 1))$, and simultaneous confidence intervals valid across all linear contrasts (Scheffé 1953).
