# Data transforms & simulations

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Data transforms, baseline removal, normalization, row summaries, fractions of total, and Monte Carlo simulation — matching the **Transform & Derive** group in **Analyze › Analyze…**. Shared settings (`confidence_level`, `multiplicity`, `selected_data_sets`) are documented in [Statistical analyses reference](../analyses.md).

---

## Data transforms, reshaping, and simulation {#analysis-transform}

Transforms apply math functions, normalization, baseline removal, transposition, row pruning, formula filters, synthetic XY simulation, or row sampling without changing the source data. Each run produces a linked derived data table and a summary sheet. Transforms work with every [table archetype](../tables.md#table-archetypes) (see [Analysis Registry: `transform`](../registry/tables.html#analysis-kind-transform)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `math` (the preferred name), `transform`, `normalize`, `remove_baseline`, `baseline`, `transpose`, `prune`, `prune_rows`, `select`, `select_and_transform`, `simulate`, or `random_sample`.
- **Options and defaults:**
  - `math`: `x_transform` and `y_transform` take `none` or a preset such as `log10`, `ln`, `log2`, `exp10`, `exp`, `reciprocal`, `square`, `sqrt`, `logit`, `probit`, or `arcsin_sqrt`. `pharmacology_preset` applies classic enzyme-kinetics and radioligand transforms including `lineweaver_burk` ($1/X$ vs. $1/Y$ with zero-value guarding, double-reciprocal OLS diagnostics for apparent $V_{\max}$ and $K_m$, and an explicit reciprocal error-distortion checklist warning recommending nonlinear Michaelis–Menten regression for parameter estimation), `eadie_hofstee`, `hanes_woolf`, and `scatchard`. `error_propagation` is `replicate_endpoints` (the default) or `first_order_delta` / `delta_method`.
  - `normalize`: `zero_anchor` and `hundred_anchor` each take `column_min`, `column_max`, `column_sum`, `first_row`, `last_row`, a fixed constant, a control-column mean, or a scalar linked from another result. `output_percent` and `per_data_set` are booleans.
  - `remove_baseline`: `baseline_columns`; `baseline_kind` (`ColumnsRowWise`, `ColumnsMean`, `Constant`, `RowRangeMean`, `FirstAndLastLinear`, `OlsLinearWithX`, or `PairedEveryOtherColumn`); and `operation` (`difference`/`subtract`, `ratio`/`divide`, `percent_change`, or `fractional_change`).
  - `transpose`: `swap_row_and_column_titles` (boolean).
  - `prune_rows`: `every_k_rows` ($\ge 1$) and `average_window` (boolean).
  - `select_and_transform`: `filter_formula`, `target_archetype`, and `derived_columns`.
  - `simulate`: `seed`, `simulation_mode` (`XyCurve`, `Column`, or `Contingency2x2`), `row_count`, `replicates`, `x_min`, `x_max`, `equation_id`, `parameters`, and `noise`.
  - `random_sample`: `seed`, `sample_size`, `stratify_column`, and `proportional_allocation`.
- **Reported outputs:**
  - Each run produces a linked derived data table and a **Summary** tab (`summary`). The tab records the transform settings and, where relevant, the anchor scalars (`ZeroAnchor`, `HundredAnchor`) or the sampling fields (`sample_size`, `population_size`, `seed`).
  - Curve utilities (AUC, Savitzky–Golay and LOWESS smoothing, numerical derivatives, and cumulative integrals) are described under [Transforms and reshaping](../tables.md#transforms-and-reshaping).
- **Diagnostic checks:** When a domain guard blanks an endpoint or derivative, the transform still completes and adds a warning and a checklist note. Typical causes are `ln(u)` at $u \le 0$ and a transformed mean of zero in a Mean/%CV/N summary.
- **Edge cases and limits:**
  - On [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N, Mean/Low/High, Median/IQR, Upper/Lower Limits), `first_order_delta` scales the spread by $|g'(\text{mean})|$. When $g' < 0$, it swaps the asymmetric `-Error` and `+Error` bounds.
  - `replicate_endpoints` maps $[\text{mean} - \text{SD}, \text{mean} + \text{SD}]$ through $g$ and halves the resulting width. Exclusion notes are kept.
  - Equal anchors (`zero_anchor == hundred_anchor`) fail with an invalid-input error.
  - `random_sample` fills stratified quotas reproducibly from the recorded seed.
- **References and verification:**
  - References: JCGM 100:2008 / GUM §5.1.2 (delta-method propagation); Zar (2010) (logit, probit, angular $\arcsin\sqrt{u}$); Cleveland (1979); Savitzky & Golay (1964); Gorry (1990).
  - Verified against: `mpmath 1.3.0` (80- and 120-digit rational and transcendental benchmarks) and `R 4.6.1` ([verification overview](../../evidence/overview.md)).

---

## Row statistics (replicate summaries) {#analysis-row-statistics}

Row statistics collapse the active replicates in each row into a total, a mean (with SD, SEM, %CV, a confidence interval, or the minimum and maximum), a median (with quartiles or custom percentiles), or a geometric mean (with the geometric SD factor or a CI). The result is a derived table that further analyses and graphs can use. The analysis works with Column, XY, Grouped, and Multiple Variables tables (see [Analysis Registry: `row-statistics`](../registry/tables.html#analysis-kind-row-statistics)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `row_statistics` (the preferred name), `row_stats`, or `transform.row_statistics`.
- **Options and defaults:**
  - `summary`: `mean_sd`, `mean_sem`, `mean_cv`, `mean_ci`, `mean_min_max`, `median_quartiles`, `median_min_max`, `median_percentiles`, `geometric_mean_sd`, `geometric_mean_ci`, or `total`.
  - `upper_percentile`: with `summary: "median_percentiles"`, a custom upper quantile $p_{\text{hi}} \in (50.0, 100.0)$ (default `90`), paired with the symmetric lower quantile $100 - p_{\text{hi}}$ (`10` by default).
- **Reported outputs:**
  - **Summary** and an **Analyzable Data** table that other analyses can use. The table keeps the row labels and $X$ coordinates and adds the row summaries and the number of active replicates $N$. `mean_ci` and `geometric_mean_ci` report two-sided Student-$t$ CIs ($\text{df} = N - 1$) at the analysis confidence level (blank for $N < 2$). `median_quartiles` uses Hyndman–Fan Type-6 quartiles, whereas `median_percentiles` uses Type-7 quantiles. `mean_min_max` and `median_min_max` also emit `Range`.
- **Diagnostic checks:** Excluded and blank replicate cells are skipped. In rows that contain non-positive values, the geometric summaries are left blank and a diagnostic note explains why. On pre-summarized subcolumns, min/max/range, custom-percentile, and geometric summaries are left blank.
- **References and verification:**
  - References: Hyndman & Fan (1996) Type-6 and Type-7 quantile estimators; Kirkwood (1979) geometric SD factor.
  - Verified against: `R 4.6.1` offline transform oracles ([verification overview](../../evidence/overview.md)).

---

## Fraction of total {#analysis-fraction-of-total}

This analysis expresses each active cell as a fraction or percentage of its row total, its column total, the grand total, or all three. It can add Wilson score or exact Clopper–Pearson binomial confidence intervals. The output table can feed further analyses. The analysis works with Column, XY, Grouped, Contingency, Parts of Whole, and Multiple Variables tables (see [Analysis Registry: `fraction-of-total`](../registry/tables.html#analysis-kind-fraction-of-total)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `transform.run` with `fraction_of_total` (the preferred name) or `transform.fraction_of_total`.
- **Options and defaults:**
  - `denominator`: `column_total` (default), `row_total`, `grand_total`, or `all_three`.
  - `output_percent`: boolean. `true` (the default) reports percentages from $0$ to $100\%$; `false` reports fractions in $[0, 1]$.
  - `ci_method`: `none` (default), `wilson`, or `clopper_pearson`.
- **Reported outputs:**
  - A **Summary** tab for each selected denominator (with columns for the lower and upper two-sided Wilson score — without continuity correction — or exact Clopper–Pearson CI limits at the analysis confidence level, scaled to $0\text{–}100\%$ when `output_percent` is `true`), and an **Analyzable Data** table that can feed further statistical analyses or graphs.
- **Diagnostic checks:** A denominator that sums to zero is handled without producing `NaN`. Binomial CIs require unaveraged non-negative integer counts across the denominator basis ($0 \le k \le n, n \ge 1$); fractional, negative, pre-summarized, or multi-replicate averaged cells leave the CI columns blank with an explanatory footnote rather than failing.
- **References and verification:**
  - References: Wilson (1927); Clopper & Pearson (1934).
  - Verified against: `R 4.6.1` offline transform oracles ([verification overview](../../evidence/overview.md)).

---

## Monte Carlo simulation {#analysis-monte-carlo-simulation}

Monte Carlo simulation estimates empirical power, the coverage of confidence intervals, and the distributions of parameters by repeating a synthetic experiment many times. Each run is a bounded, reproducible loop of up to `100,000` iterations. In each iteration CurveBook:

1. re-simulates an upstream synthetic table,
2. runs a downstream transform, test, or nonlinear regression that is chained to it,
3. records the chosen scalar outputs, and
4. classifies the iteration with user-defined `"Hit"` rules.

Fits that are flagged or did not converge can be excluded. The results are summarized on separate `Hits`, `Not Hits`, and `All` tabs. The analysis works with every [table archetype](../tables.md#table-archetypes) (see [Analysis Registry: `monte-carlo-simulation`](../registry/tables.html#analysis-kind-monte-carlo-simulation)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `monte_carlo` (the preferred name), `monte_carlo_simulation`, or `stats.monte_carlo`.
- **Options and defaults:**
  - `seed`: a 64-bit seed that makes the synthetic table in each iteration reproducible.
  - `iterations`: a positive integer, at most `100,000`.
  - `downstream_result_sheet_id`: the downstream result sheet that is recomputed in each iteration. If `tracked_scalars` is omitted, up to 8 finite scalars from this sheet are tracked automatically.
  - `tracked_scalars`: a list of scalar references, `{ label, result_sheet_id, parameter_key, data_set_index }`, recorded in each iteration.
  - `hit_rules`: threshold rules that classify each retained iteration as a hit or not a hit (for example, $P < 0.05$ for empirical power, or a rule that checks CI coverage).
  - `exclude_flagged_fits`: boolean. When set, CurveBook applies `fit_flag_rules.exclude_flagged_from_summary` and leaves ambiguous or non-converged nonlinear fits out of the summary distributions.
- **Reported outputs:**
  - **Overview** (`mc-overview`): the numbers of retained, flagged, hit, and non-hit iterations; the hit rate as both a proportion and a percentage; and a two-sided Wilson score confidence interval for the hit rate (%) at the analysis confidence level.
  - Summary tabs (`mc-summary-all`, `mc-summary-hits`, `mc-summary-not-hits`): for each tracked scalar, `N`, `Mean`, `SD`, `SEM`, `Median`, `Q1`, `Q3`, `IQR`, `Min`, `Max`, `2.5%`, and `97.5%` (computed with Hyndman–Fan Type-6 quantiles).
  - Per-iteration preview tabs (`mc-iterations-all`, `mc-iterations-hits`, `mc-iterations-not-hits`) and **Analyzable Data**: the tracked scalar values and hit status of each iteration, available for histograms, normality checks, or distribution plots.
- **Diagnostic checks:** The analysis checks that `downstream_result_sheet_id` and `tracked_scalars` are actually linked to the upstream simulated table. It stops promptly when you cancel it, and it records iterations that were excluded as flagged or that failed, without stopping the study.
- **References and verification:**
  - References: Robert & Casella (2004) *Monte Carlo Statistical Methods*; Motulsky & Christopoulos (2004).
  - Verified against: engine integration tests that confirm reproducible results, correct partitioning into `Hits`, `Not Hits`, and `All`, and correct filtering by `fit_flag_rules.exclude_flagged_from_summary` ([verification overview](../../evidence/overview.md)).
