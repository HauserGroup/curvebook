# Data transforms & simulations

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Data transforms, baseline removal, normalization, row summaries, and fractions of total — matching the **Transform & Derive** group in **Analyze › Analyze…** — plus Monte Carlo simulation, which is available through automation only. Shared settings (`confidence_level`, `multiplicity`, `selected_data_sets`) are documented in [Statistical analyses reference](../analyses.md).

---

## Data transforms, reshaping, and simulation {#analysis-transform}

### Overview & when to use

Use transforms to apply mathematical functions, normalize scales, remove baselines, transpose or prune rows, filter columns with formulas, simulate synthetic datasets, or draw reproducible random samples without altering your source table. Open these tools from **Analyze › Analyze…** under **Transform & Derive**. Each run produces a linked derived data table and a summary sheet, and works with every [table archetype](../tables.md#table-archetypes).

Supported operations include:

- **Math transforms:** Standard functions (`log10`, `ln`, `log2`, `exp10`, `exp`, reciprocal, square, square root, logit, probit, angular $\arcsin\sqrt{u}$, concentration to $\log_{10}[\text{M}]$ and $-\log_{10}[\text{M}]$) plus classic pharmacology and enzyme-kinetics presets (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard, and, through automation only, Hill). The dialog offers a subset of the standard functions for each axis; the rest are available through automation. **All** linearising presets (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard, Hill) are for visual inspection and display only; always fit raw observations directly via nonlinear regression for parameter estimation (Dowd & Riggs 1965; Leatherbarrow 1990). Lineweaver–Burk ($1/X$ vs. $1/Y$) guards zero values, reports double-reciprocal OLS diagnostics for apparent $V_{\max}$ and $K_m$, and warns about reciprocal error distortion.
- **Normalize:** Rescales data between `0%` and `100%` (or `0` and `1`) using column min/max/sum, first/last row, fixed constants, control-column means, or (automation only) scalars linked from another result. Avoid normalizing blocked or paired data to Control = `100%` before running one-way ANOVA or one-sample tests against `100%`—analyze raw data with a blocked or paired model instead so control variance remains in the model (Lew 2007). For dose–response display, compute control normalization from the fitted model rather than modifying raw data before fitting, and never delete normalized values falling outside `0–100%`.
- **Remove baseline:** Subtracts, divides by, or computes percent/fractional change relative to row-wise baseline columns, baseline-column means, a constant, a row-range mean, a linear trend between first and last rows, an OLS linear trend against $X$, or paired alternating columns. When adjusting a response for a baseline or covariate (such as body weight, protein, or pre-treatment score), ANCOVA on the measured scale is generally preferable to dividing $Y$ by $X$ unless $Y$ vs. $X$ is strictly proportional through the origin (Curran-Everett 2013).
- **Reshape & sample:** Transpose rows and columns, prune every $k$ rows (with optional window averaging), filter and derive columns by formula, simulate synthetic XY curves from a deterministic seed (column samples and $2 \times 2$ contingency tables through automation only), or draw random (optionally stratified) row samples (drawing a fresh unpredictable recorded seed by default unless you supply one).

Curve utilities (AUC, Savitzky–Golay and LOWESS smoothing, numerical derivatives, and cumulative integrals) are documented under [Transforms and reshaping](../tables.md#transforms-and-reshaping) and [XY regression, curves & calibration](xy-regression.md).

### Reported outputs & interpretation

Each run produces a linked derived data table that feeds downstream analyses and graphs, plus a **Summary** tab recording the transform settings, anchor values, or sampling metadata. See [Analysis Registry: `transform`](../registry/tables.html#analysis-kind-transform) for the complete output and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Error propagation on pre-summarized tables:** On [pre-summarized subcolumns](../tables.md#subcolumn-modes) (Mean/SD/N, Mean/SEM/N, Mean/%CV/N, Mean/Low/High, Median/IQR, Upper/Lower Limits), replicate-endpoints propagation (default) maps $[\text{mean} - \text{SD}, \text{mean} + \text{SD}]$ through $g$ and halves the width. First-order delta-method propagation scales spread by $|g'(\text{mean})|$ and swaps asymmetric lower/upper error bounds when $g' < 0$. Exclusion notes are preserved.
- **Domain guards:** When a domain guard blanks an endpoint or derivative (such as $\ln(u)$ at $u \le 0$, or a transformed mean of zero in Mean/%CV/N), the transform completes and records a warning in the checklist.
- **Anchor and seed validation:** Equal normalization anchors fail with an invalid-input error. Random sampling fills stratified quotas reproducibly from the recorded seed.

### Defaults {#transform-defaults}

| Operation | Setting | Default |
|---|---|---|
| **Math transform** | Error propagation & shorthand fallback | `error_propagation = replicate_endpoints`, `asymmetric_ci_policy = default`, `interchange_xy = false`; omitting all transform keys applies `log10` to *Y* |
| **Normalize** | Output scale & scope | Percentage scale (`0%–100%`) when enabled; configurable anchors (`zero_anchor`, `hundred_anchor`) and `per_data_set` |
| **Remove baseline** | Baseline source & retention | Row-wise across `baseline_columns`, `retain_unselected_columns = false` |
| **Random sample** | Seed & stratified allocation | Fresh unpredictable recorded JS-safe seed when omitted; `proportional_allocation = true` when stratified |
| **Simulate** | Target archetype | XY parametric curve with deterministic recorded seed |

### References & verification

- **References:** JCGM 100:2008 / GUM §5.1.2 (delta-method propagation); Zar (2010) (logit, probit, angular $\arcsin\sqrt{u}$); Dowd & Riggs (1965); Leatherbarrow (1990); Lew (2007); Curran-Everett (2013); Cleveland (1979); Savitzky & Golay (1964); Gorry (1990).
- **Verification:** Verified against high-precision mpmath rational and transcendental benchmarks and R reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `math` (preferred), `transform`, `normalize`, `remove_baseline`, `baseline`, `transpose`, `prune`, `prune_rows`, `select`, `select_and_transform`, `simulate`, or `random_sample`.
- **Key options:**
  - `math`: `x_transform`, `y_transform`, `pharmacology_preset` (`lineweaver_burk`, `eadie_hofstee`, `hanes_woolf`, `scatchard`), `error_propagation` (`replicate_endpoints` or `first_order_delta`), `interchange_xy`, `zero_x_substitute` (in the units of the X column, applied before `x_transform`). **Dose-0 warning:** Substituting an arbitrary nonzero constant for dose 0 via `zero_x_substitute` distorts log-dose curve-fit estimates; for nonlinear dose–response estimation, keep dose 0 at exact `0` using concentration-scale models and display dose 0 via a broken log axis rather than substituting a constant before `log10`. Y changes only if you set `y_transform`; a request that sets none of `x_transform`, `y_transform`, `pharmacology_preset`, or `interchange_xy` takes log10 of Y.
  - `normalize`: `zero_anchor`, `hundred_anchor`, `output_percent`, `per_data_set`.
  - `remove_baseline`: `baseline_columns`, `baseline_kind`, `operation` (`difference`/`subtract`, `ratio`/`divide`, `percent_change`, `fractional_change`).
  - `transpose` / `prune_rows` / `select_and_transform`: `swap_row_and_column_titles`, `every_k_rows`, `average_window`, `filter_formula`, `target_archetype`, `derived_columns`.
  - `simulate` / `random_sample`: `seed`, `simulation_mode`, `row_count`, `replicates`, `x_min`, `x_max`, `equation_id`, `parameters`, `noise`, `sample_size`, `stratify_column`, `proportional_allocation`.
- **Full wire schema:** See [Analysis Registry: `transform`](../registry/tables.html#analysis-kind-transform) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Row statistics (replicate summaries) {#analysis-row-statistics}

### Overview & when to use

Use row statistics to collapse active replicates in each row into a summary table that downstream analyses and graphs can use. Open it from **Analyze › Analyze…** under **Transform & Derive**. It works with **Column**, **XY**, **Grouped**, and **Multiple Variables** tables.

Available summaries are row total, mean (with SD, SEM, %CV, confidence interval, or min/max/range), median (with quartiles, min/max/range, or custom symmetric percentiles), and geometric mean (with geometric SD factor or confidence interval).

### Reported outputs & interpretation

- **Summary** and **Analyzable Data:** Preserves row labels and $X$ coordinates alongside the chosen row summary and active replicate count $N$.
- **Intervals and quantiles:** Mean and geometric-mean CIs use two-sided Student-*t* intervals ($\text{df} = N - 1$) at the analysis confidence level (blank when $N < 2$). Median with quartiles uses Hyndman–Fan Type-6 quartiles; median with custom percentiles uses Type-7 quantiles. Min/max summaries also report `Range`.

See [Analysis Registry: `row-statistics`](../registry/tables.html#analysis-kind-row-statistics) for the complete output catalog.

### Assumptions, diagnostics & edge cases

- **Excluded and blank cells:** Excluded and blank replicates are skipped automatically.
- **Non-positive values:** In rows containing zero or negative values, geometric summaries are left blank with an explanatory diagnostic note.
- **Pre-summarized subcolumns:** Min/max/range, custom-percentile, and geometric summaries require raw replicates and are left blank on pre-summarized inputs.

### Defaults {#row-statistics-defaults}

| Setting | Default |
|---|---|
| Summary family | Mean and SD (`summary = mean_sd`) |
| Custom upper percentile (`median_percentiles`) | `90.0` (10th and 90th percentiles) |

### References & verification

- **References:** Hyndman & Fan (1996) Type-6 and Type-7 quantile estimators; Kirkwood (1979) geometric SD factor.
- **Verification:** Verified against R reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `row_statistics` (preferred), `row_stats`, or `transform.row_statistics`.
- **Key options:** `summary` (`mean_sd`, `mean_sem`, `mean_cv`, `mean_ci`, `mean_min_max`, `median_quartiles`, `median_min_max`, `median_percentiles`, `geometric_mean_sd`, `geometric_mean_ci`, `total`) and `upper_percentile` in $(50.0, 100.0)$ (default `90`, paired with $100 - p_{\text{hi}}$) for `median_percentiles`.
- **Full wire schema:** See [Analysis Registry: `row-statistics`](../registry/tables.html#analysis-kind-row-statistics) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Fraction of total {#analysis-fraction-of-total}

### Overview & when to use

Use this analysis to express every active cell as a fraction or percentage of its column total, row total, grand total, or all three, with optional Wilson score or exact Clopper–Pearson binomial confidence intervals. Open it from **Analyze › Analyze…** under **Transform & Derive**. It works with **Column**, **XY**, **Grouped**, **Contingency**, **Parts of Whole**, and **Multiple Variables** tables.

### Reported outputs & interpretation

- **Summary:** One summary tab per selected denominator, reporting the fraction or percentage ($0\text{–}100\%$) and optional two-sided Wilson score (without continuity correction) or exact Clopper–Pearson confidence limits scaled to match the chosen output units.
- **Analyzable Data:** A derived table that can feed downstream statistical analyses or graphs.

See [Analysis Registry: `fraction-of-total`](../registry/tables.html#analysis-kind-fraction-of-total) for the complete output catalog.

### Assumptions, diagnostics & edge cases

- **Zero totals:** A denominator summing to zero is handled cleanly without producing `NaN`.
- **Binomial CI requirements:** Confidence intervals require unaveraged non-negative integer counts across the denominator basis ($0 \le k \le n, n \ge 1$). Fractional, negative, pre-summarized, or multi-replicate averaged cells leave CI columns blank with an explanatory footnote rather than failing.

### Defaults {#fraction-of-total-defaults}

| Setting | Default |
|---|---|
| Denominator | Column total (`denominator = column_total`) |
| Output scale & CIs | Percentages (`output_percent = true`), no binomial CI (`ci_method = none`) |

### References & verification

- **References:** Wilson (1927); Clopper & Pearson (1934).
- **Verification:** Verified against R reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `transform.run` with `kind` set to `fraction_of_total` (preferred) or `transform.fraction_of_total`.
- **Key options:** `denominator` (`column_total` default, `row_total`, `grand_total`, `all_three`), `output_percent` (boolean, default `true`), and `ci_method` (`none` default, `wilson`, `clopper_pearson`).
- **Full wire schema:** See [Analysis Registry: `fraction-of-total`](../registry/tables.html#analysis-kind-fraction-of-total) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Monte Carlo simulation {#analysis-monte-carlo-simulation}

### Overview & when to use

Use Monte Carlo simulation to estimate empirical statistical power, confidence-interval coverage, or sampling distributions of fitted parameters by repeating a synthetic experiment up to `100,000` times. It has no desktop dialog yet; run it with the automation commands below. It works with every [table archetype](../tables.md#table-archetypes).

In each reproducible iteration, CurveBook:

1. Re-simulates an upstream synthetic table from the recorded seed.
2. Runs a chained downstream transform, hypothesis test, or nonlinear regression.
3. Records the tracked scalar outputs.
4. Classifies the iteration using user-defined hit rules (such as $P < 0.05$ for empirical power, or whether a confidence interval covers a true parameter).

Ambiguous or non-converged nonlinear fits can be excluded automatically from the summary distributions.

### Reported outputs & interpretation

- **Overview:** Counts of retained, flagged, hit, and non-hit iterations; hit rate as both a proportion and a percentage; and a two-sided Wilson score confidence interval for the hit rate (%) at the analysis confidence level.
- **Summary tabs** (**All**, **Hits**, **Not Hits**): For each tracked scalar, reports $N$, mean, SD, SEM, median, Q1, Q3, IQR, min, max, and 2.5% and 97.5% percentiles (Hyndman–Fan Type-6 quantiles).
- **Iteration previews** and **Analyzable Data**: Per-iteration tracked values and hit status, ready for histograms, normality checks, or distribution plots.

See [Analysis Registry: `monte-carlo-simulation`](../registry/tables.html#analysis-kind-monte-carlo-simulation) for the complete output and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Upstream linkage:** The analysis verifies that the downstream result sheet and tracked scalars are linked to the upstream simulated table.
- **Failed or flagged iterations:** Iterations that fail or are excluded as flagged fits are recorded in the overview without halting the study.
- **Cancellation:** Long runs stop promptly if you cancel them.

### Defaults {#monte-carlo-defaults}

| Setting | Default |
|---|---|
| Seed & iterations | `seed = 42`, `iterations = 1,000` (hard cap `100,000`) |
| Tracked scalars & flagged fits | Auto-tracks up to 8 finite scalars when `tracked_scalars` is empty; `exclude_flagged_fits = false` |

### References & verification

- **References:** Robert & Casella (2004) *Monte Carlo Statistical Methods*; Motulsky & Christopoulos (2004).
- **Verification:** Verified for deterministic seed reproducibility, exact hit/non-hit partitioning, Wilson score hit-rate interval accuracy, and exclusion of flagged or non-converged fits across synthetic study designs ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `monte_carlo` (preferred), `monte_carlo_simulation`, or `stats.monte_carlo`.
- **Key options:** `seed` (64-bit integer), `iterations` (positive integer up to `100,000`), `downstream_result_sheet_id`, `tracked_scalars` (optional list of `{ label, result_sheet_id, parameter_key, data_set_index }`; tracks up to 8 finite scalars automatically when omitted), `hit_rules`, and `exclude_flagged_fits` (boolean).
- **Full wire schema:** See [Analysis Registry: `monte-carlo-simulation`](../registry/tables.html#analysis-kind-monte-carlo-simulation) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
