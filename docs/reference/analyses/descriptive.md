# Descriptive statistics & distributions

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Column descriptive statistics, normality and lognormality tests, Q–Q coordinates, univariate outlier detection, and frequency distributions — from the **Column** group in **Analyze › Analyze…**. For group comparisons (*t*-tests, ANOVA, nested tests, Bland–Altman, ROC, Levene, *P*-value stack, and power), see [Column group comparisons](column.md). Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Column descriptive statistics, normality, and one-sample tests {#analysis-descriptive-stats}

### Overview & when to use

Use this analysis to summarize column distributions, test for Gaussian or lognormal distributions, generate Q–Q plot coordinates, and optionally run one-sample tests against a hypothetical value $\mu_0$ (automation only). In the desktop app, use [Two-Group and One-Sample Tests](column.md#analysis-two-group-comparison) for one-sample tests. Open it from **Analyze › Analyze…** under **Column**. It works with **Column**, **XY**, **Grouped**, and **Multiple Variables** tables.

Key options let you choose:

- **Replicate handling:** Collapse replicate subcolumns to row means (default), summarize each subcolumn separately, or pool all active replicates into one grand sample.
- **Display & defaults:** New Descriptive Statistics analyses display the five everyday summary groups by default — Min/Max/Range, Quartiles/Median/IQR, Mean/SD/SEM, CI of Mean, and %CV (alongside always-visible `Number of values` and `Excluded values`) — and leave the normality test battery off by default so routine descriptive tables do not act as a pretest gate. Additional metrics and options — CI of SD, CI of median, geometric/harmonic/quadratic means, skewness and excess kurtosis, sum, robust spread (MAD, $S_n$, $Q_n$), trimmed mean, custom percentiles, quantile estimator, and bootstrap median CI — are staged under **More statistics** and can be toggled on or saved as your personal default for future runs. Existing saved projects keep their previously saved metric selections and normality settings intact. You can also set displayed significant digits (`1` to `15` or automatic) while keeping stored values in full double precision.
- **Custom percentiles & bootstrap median CI:** Under **More statistics**, request symmetric Hyndman–Fan Type-6 or Harrell–Davis percentiles $(100 - p_{\text{hi}}, p_{\text{hi}})$ or a deterministic nonparametric bootstrap confidence interval (BCa or percentile) for the sample median on raw observations.
- **Normality, Q–Q plots & one-sample tests:** Turn on the normality and lognormality battery when needed, or run the standalone **Normality and Lognormality Tests** analysis directly. Standalone normality analyses lead with **Normal & Lognormal Q–Q** coordinates and **Shapiro–Wilk *W*** ($3 \le n \le 5000$) as the primary headline test, with Anderson–Darling $A^{2*}$, D'Agostino–Pearson $K^2$ ($n \ge 8$), and Lilliefors Kolmogorov–Smirnov $D$ ($n \ge 5$) reported as secondary tests. Automation requests can also set `hypothetical_value` ($\mu_0$) for one-sample Student *t* and Wilcoxon signed-rank tests.

### Reported outputs & interpretation

- **Descriptive Summary:** By default reports sample size $N$, minimum, 25th percentile, median, 75th percentile, maximum, IQR, range, mean, SD, SEM, confidence interval of the mean, and %CV. Under **More statistics**, you can also include confidence intervals of the SD ($\chi^2$ normal-theory) and median (exact discrete binomial order-statistic interval for $n \ge 3$ with its achieved coverage), optional bootstrap median CI and SE (displaying `N/A (<reason>)` with a footnote if degenerate), geometric mean and geometric SD factor with CI (when all values $> 0$), harmonic mean and quadratic mean (RMS) with CIs, skewness ($G_1$), excess kurtosis ($G_2$), sum, robust spread (unscaled and consistency-scaled MAD, Rousseeuw–Croux $S_n$ and $Q_n$), and symmetric trimmed mean.
- **Diagnostics (Normality):** Leads with **Shapiro–Wilk *W*** ($3 \le n \le 5000$) as the primary test, followed by Anderson–Darling $A^{2*}$ ($n \ge 8$), D'Agostino–Pearson $K^2$ ($n \ge 8$), and Lilliefors Kolmogorov–Smirnov $D$ ($n \ge 5$) on raw data and, when strictly positive, on $\ln(Y)$, plus the normal-versus-lognormal log-likelihood ratio and relative likelihood. Unavailable cells in small-$n$ normality tables display an em dash (`—`).
- **Normal & Lognormal Q–Q:** Blom (1958) plotting positions $p_i = (i - 3/8)/(n + 1/4)$ and expected normal ($\bar{x} + s \cdot z_i$) and lognormal coordinates on both the $\ln(Y)$ and original scales for Q–Q plotting.
- **Summary (One-sample tests):** When $\mu_0$ is set, reports the one-sample *t* test ($t, \text{df}, P$) and Wilcoxon signed-rank test ($W = W^+ - W^-, P$), omitting zero differences ($y_i = \mu_0$).

See [Analysis Registry: `descriptive-stats`](../registry/tables.html#analysis-kind-descriptive-stats) for the complete table and linkable scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics & low-power note ($n < 8$):** Reports the Shapiro–Wilk result for each column (informational when $P > \alpha$, warning when $P \le \alpha$) and lists ignored non-numeric text cells. Whenever any group has $n < 8$ active observations, CurveBook adds a non-blocking informational low-power note explaining that formal normality tests have very low power to detect non-Gaussianity at small sample sizes (and D'Agostino–Pearson requires $n \ge 8$), that a non-rejecting *P* value does not confirm normality, and to inspect Q–Q output alongside study-design context (Rochon et al. 2012; Razali & Wah 2011). Conversely, at large $n$, normality tests can flag trivial departures from Gaussianity that have negligible practical effect on inference.
- **Pre-summarized subcolumns:** On [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N), CurveBook reconstructs the exact pooled mean, SD, SEM, $N$, and CI of the mean. Quantiles, medians, Q–Q plots, bootstrap median CIs, and normality/Wilcoxon tests require raw values and are omitted (requesting bootstrap CIs on pre-summarized tables returns a validation error).
- **Bootstrap limits:** Requires raw observations with $n \ge 2$, bounded to $n \le 20{,}000$ per column and $B \cdot n \le 10^8$ draws; BCa median intervals use an exact $O(n \log n)$ closed-form jackknife.
- **Zero variance & empty columns:** Constant columns report constant summaries and omit *t* statistics. Columns with no finite numeric values return an empty-input error.

### Defaults {#descriptive-defaults}

| Setting | Default |
|---|---|
| Replicate aggregation | Row means (`row_means`) |
| Displayed metric groups (new analyses) | 5 core groups: Min/Max/Range, Quartiles/Median/IQR, Mean/SD/SEM, CI of Mean, %CV (all 12 legacy groups preserved on reopened saved files) |
| Normality battery & Q–Q tabs | `run_normality_battery = false`, `emit_qq_tabs = false` for new Descriptive Statistics (`true` for standalone Normality & Lognormality and legacy saved files) |
| Quantile estimator & trimming | Hyndman–Fan Type-6 (`hyndman_fan_type6`), `trim_proportion = 0.20` when trimmed mean is enabled |
| Optional outputs | `custom_upper_percentile`, `hypothetical_value`, and `bootstrap_ci` unset (`bca`, `2,000` resamples, seed `42` when enabled); `include_x_column = false` |

### References & verification

- **References:** Hyndman & Fan (1996) Type-6 quantiles; Efron (1987), Efron & Tibshirani (1993) & DiCiccio & Efron (1996) (Percentile and BCa bootstrap); Royston (1995) AS R94; D'Agostino, Belanger & D'Agostino (1990); Anscombe & Glynn (1983); Stephens (1986); Lilliefors (1967) & Dallal & Wilkinson (1986); Pratt (1959) & Hollander, Wolfe & Chicken (2014); Kirkwood (1979); Rochon, Gondan & Kieser (2012); Razali & Wah (2011).
- **Verification:** Verified against NIST StRD Univariate benchmarks, R, SciPy, statsmodels, and high-precision mpmath BCa formulas ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `descriptive_stats` (preferred), `descriptive`, or `column_stats`.
- **Key options:** `aggregation` (row means, per subcolumn, or pooled grand sample), `custom_upper_percentile` in $[50.0, 100.0)$, `run_normality_battery` (default `false` for new Descriptive Statistics; legacy files omitting the field deserialize as `true`), `normality_only`, `emit_qq_tabs`, `hypothetical_value`, `visible_metrics` (omitting `visible_metrics` uses the concise five-group default; passing a partial object defaults omitted standard groups to `true` for backward-compatible scripting), `significant_digits` (`1..=15`), `save_as_default`, and `bootstrap_ci` (`method`: `bca` or `percentile`, `resamples`: `200..=50_000`, `seed`: `0..=9_007_199_254_740_991`).
- **Full wire schema:** See [Analysis Registry: `descriptive-stats`](../registry/tables.html#analysis-kind-descriptive-stats) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Outlier detection (Grubbs and ROUT) {#analysis-outlier-detection}

### Overview & when to use

Use outlier detection to screen each column independently for one or more univariate outliers. Open it from **Analyze › Analyze…** under **Column**. It works with **Column**, **XY**, **Grouped**, and **Multiple Variables** tables.

- **ROUT (default):** Robust outlier detection controlling the false discovery rate $Q \in (0, 100]\%$ (default `1.0`%). It estimates a robust center via Cauchy/Lorentzian IRLS initialized at the median, computes the 68.27th-percentile RSDR, and screens the furthest 30% of observations via Benjamini–Hochberg step-up.
- **Grubbs (ESD):** Normal-theory extreme studentized deviate test at significance level $\alpha \in (0, 1)$ (default `0.05`), testing either a single outlier (default) or multiple outliers via the sequential ESD procedure.

### Reported outputs & interpretation

- **Summary (Identified Outliers):** Lists each flagged candidate outlier's column, 1-based row index, observed value, test statistic ($G$, or $t_i = |y_i - M| / \text{RSDR}$ for ROUT), and threshold or raw two-sided Student-*t* *P* value.

See [Analysis Registry: `outlier-detection`](../registry/tables.html#analysis-kind-outlier-detection) for linkable scalar keys (`OutlierCount`, `RobustCenter`, `RSDR`).

### Assumptions, diagnostics & edge cases

- **Scientific judgment & false-flag rate:** Outlier tools flag *candidates*—never confirmed bad values—and whether to exclude a flagged observation is always an experimental decision based on how the data were collected. ROUT assumes an independent Gaussian core and still produces false candidate flags in ~1–3% of clean Gaussian datasets at $Q = 1\%$. The checklist notes Grubbs's normality assumption, summarizes the ROUT screen, and reports the flagged count.
- **Sample size & zero spread:** Both methods require $n \ge 3$ active values. Grubbs reports zero outliers when $\text{SD} = 0$. ROUT resists masking from multiple extreme outliers and avoids division by zero when the clean core has zero spread. Non-numeric cells are ignored and noted.

### Defaults {#outlier-defaults}

| Setting | Default |
|---|---|
| Detection method | **ROUT** (`fdr_q_percent = 1.0`%) |
| Grubbs ESD (when selected) | `alpha = 0.05`, single-outlier test (`iterative = false`) |

### References & verification

- **References:** Grubbs (1969); Rosner (1983) generalized ESD; Motulsky & Brown (2006) ROUT; Benjamini & Hochberg (1995).
- **Verification:** Verified against the NIST/SEMATECH e-Handbook Grubbs benchmark and Motulsky & Brown (2006) ROUT reference cases ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `outliers` (preferred), `outlier`, `rout`, or `grubbs` (select the variant via `kind`, not a top-level `method` key).
- **Key options:** `fdr_q_percent` in $(0.0, 100.0]$ (default `1.0`, ROUT; curve fitting caps ROUT at `50.0`), `alpha` in $(0.0, 1.0)$ (default `0.05`, Grubbs), and `iterative` (boolean, default `false`, Grubbs ESD).
- **Full wire schema:** See [Analysis Registry: `outlier-detection`](../registry/tables.html#analysis-kind-outlier-detection) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Frequency distribution {#analysis-frequency-distribution}

### Overview & when to use

Use frequency distribution to bin numeric observations into uniform right-closed intervals $[e_0, e_1], (e_1, e_2], \dots, (e_{k-1}, e_k]$, tabulate counts, relative frequencies, percentages, probability densities, or cumulative distributions, optionally overlay a fitted Gaussian curve, and create a linked histogram graph. Open it from **Analyze › Analyze…** under **Column**. It works with **Column**, **XY**, **Grouped**, and **Multiple Variables** tables.

Choose automatic binning by Freedman–Diaconis ($h = 2\,\text{IQR}\,n^{-1/3}$ with Hyndman–Fan Type-7 quartiles, default), Scott's rule ($h = 3.5\,s\,n^{-1/3}$), Sturges's rule ($k = \lceil \log_2 n \rceil + 1$), or an explicit positive bin width, with optional first and last bin centers. Replicate subcolumns can be pooled (default), collapsed to row means, or binned per subcolumn.

### Reported outputs & interpretation

- **Frequency distribution:** Lower edge, upper edge, bin center, and selected frequency scale for each series.
- **Bin counts, densities & cumulative distribution:** Complete per-bin table of counts, relative frequencies ($c_j / N$), percentages ($100\,c_j / N$), probability densities ($c_j / (N\,w_j)$), cumulative counts, cumulative frequencies ($\text{ECDF}(e_{j+1})$), and cumulative percentages.
- **Distribution summary:** Per-series $N$, excluded count, underflow/overflow tail counts, bin count, bin width, mean, SD, and IQR.
- **Analyzable Data:** An XY table of bin centers and chosen frequency values for downstream curve fitting or plotting, plus an optional 201-point Gaussian overlay.

See [Analysis Registry: `frequency-distribution`](../registry/tables.html#analysis-kind-frequency-distribution) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics:** Records the active binning rule and bin width, warns on automatic fallbacks for constant data or zero IQR, warns when explicit bounds leave observations in underflow or overflow tails, warns if a Gaussian overlay cannot be drawn ($n < 2$ or zero variance), and lists ignored non-numeric cells.
- **Underflow in cumulative curves:** When explicit bounds omit lower-tail values, cumulative counts still include values strictly below the first bin edge so cumulative frequency matches the exact empirical CDF.
- **Input & bin limits:** Rejects pre-summarized subcolumns, non-positive widths, and configurations exceeding `10,000` bins. Constant data or $n = 1$ uses a single unit-width bin $[c - 0.5, c + 0.5]$.

### Defaults {#frequency-defaults}

| Setting | Default |
|---|---|
| Binning rule & bounds | **Freedman–Diaconis** (`freedman_diaconis`), automatic first/last bin centers |
| Output scale & overlay | Raw counts (`counts`), `overlay_gaussian = false` |
| Replicates & graph | Pool all replicates (`pooled_grand_sample`), `create_histogram_graph = true` |

### References & verification

- **References:** Sturges (1926); Scott (1979); Freedman & Diaconis (1981); Hyndman & Fan (1996).
- **Verification:** Verified against R (`hist`, `nclass.*`, `ecdf`, `dnorm`, `pnorm`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `frequency_distribution` (preferred), `frequency`, `histogram`, `freq_dist`, or `stats.frequency_distribution`.
- **Key options:** `binning_rule` (or `binning` / `bin_width`), `first_bin_center`, `last_bin_center`, `output_mode` (or `output`), `overlay_gaussian` (default `false`), `aggregation`, and `create_histogram_graph` (default `true`).
- **Full wire schema:** See [Analysis Registry: `frequency-distribution`](../registry/tables.html#analysis-kind-frequency-distribution) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
