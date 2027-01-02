# Grouped & multifactor analyses

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Two-way, three-way, and multifactor ANOVA / AR(1) REML mixed-effects models, and multiple row-wise tests — matching the **Grouped** group in **Analyze › Analyze…**. Shared settings (`confidence_level`, `multiplicity`, `selected_data_sets`) are documented in [Statistical analyses reference](../analyses.md).

---

## Two-way, three-way, and multifactor ANOVA / REML {#analysis-factorial-anova}

### Overview & when to use

Use this analysis to compare group means across two or more experimental factors with fixed effects, repeated measures, or restricted maximum likelihood (REML) mixed-effects models. Open it from **Analyze › Analyze…** under **Grouped**.

It supports two-way and three-way $2 \times 2 \times K$ designs on **Grouped** tables (4 grouped columns encoding the $2 \times 2$ factors across $K$ rows), and $N$-way multifactor designs on **Multiple Variables** tables. You can choose Type III (marginal, default for unbalanced designs) or Type I (sequential) sums of squares, Greenhouse–Geisser (default for new repeated-measures analyses) or Huynh–Feldt sphericity corrections for repeated measures, Kenward–Roger (default) or Satterthwaite denominator degrees of freedom, and compound-symmetry, unstructured, or first-order autoregressive AR(1) residual covariance structures.

Post-hoc comparisons are **off by default** (`none`) because the comparison family depends on your scientific question. When you opt in to post-hoc comparisons in the parameters dialog—or by passing `all_pairs_factor`, `control_column`, or `selected_pairs` in shorthand CLI/MCP commands—you can scope all-pairs simple effects to a **single target factor** (`all_pairs_factor`) rather than running every multi-factor comparison at once. Opt-in factorial post-hoc comparisons default to **Holm–Bonferroni** across that factor's comparison family (`two_factor_families`), with **Tukey HSD**, **Dunnett**, **Holm–Šídák**, and other multiplicity procedures right beside it (see [Statistical analyses reference](../analyses.md)). An optional heteroscedasticity check computes the Spearman rank correlation between fitted cell means and absolute residuals $|y - \hat{y}|$ for homoscedasticity diagnostic plotting.

### Reported outputs & interpretation

- **ANOVA Table:** Main effects, interactions, and subject and residual terms with SS, df, MS, $F$ (or Kenward–Roger $F^*$), *P*, partial $\eta^2_p$, and $\eta^2$.
- **Diagnostics:** Greenhouse–Geisser and Huynh–Feldt $\varepsilon$ sphericity estimates for each repeated-measures factor, plus optional heteroscedasticity test results.
- **Parameters and CIs** and **Covariance Matrix:** REML variance components and estimated unstructured or AR(1) covariance and correlation matrices.
- **Multiple Comparisons:** Pairwise, control-versus-all, or selected-pairs contrasts across simple or main effects.

See [Analysis Registry: `factorial-anova`](../registry/tables.html#analysis-kind-factorial-anova) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Checklist diagnostics & guardrails:** Reports sphericity $\varepsilon$ against its thresholds, REML boundary and convergence warnings, dropped empty levels, zero-variance cells, and missing-cell notes. It does not test the residuals for normality; a Spearman test for unequal variance is available through automation only. Non-rejecting ANOVA assumption checks remain quietly in the **Interpret Result** pane rather than crowding the top of the result sheet, while warnings stay prominent.
- **Interaction & FWER guardrails:** When simple-effect comparisons cross $\alpha$ in one slice of a two-way design but not another while the omnibus interaction test has $P \ge \alpha$, CurveBook adds a factual note pointing directly to the interaction *P* value (Gelman & Stern 2006). Every post-hoc table states its family size, correction, and error rate controlled, and reports every comparison in the family.
- **Raw replicates required:** Pre-summarized subcolumns on Grouped tables are rejected because factorial models require raw observations.
- **Empty levels:** Empty or fully excluded factor levels are dropped before Type III coding.
- **Split-plot repeated measures:** Two-way split-plot designs with unequal between-subject group sizes and complete within-subject observations use classical split-plot RM ANOVA (separate between- and within-subject error strata with pooled within-group sphericity). They upgrade to REML only when within-subject observations are missing (when REML on missing data is enabled) or when REML or unstructured covariance is requested.
- **Missing cells and covariance fallback:** If REML on missing data is disabled, missing repeated-measures cells return an error. When an unstructured covariance matrix is under-observed or not positive definite, the model falls back to compound symmetry and records the reason.

### Defaults {#factorial-anova-defaults}

| Setting | Default |
|---|---|
| Sums of squares & interactions | Type III marginal (`type_iii`), `max_interaction_order = 2` (`3` for three-way) |
| Matching & sphericity correction | Between-subjects (`repeated_measures = none`); new repeated-measures analyses default to **Greenhouse–Geisser** (`greenhouse_geisser`) |
| REML mixed-effects settings | `fit_reml_on_missing = true`, `df_method = kenward_roger`, `residual_covariance = compound_symmetry`, `reml_zero_variance_policy = bound_at_zero` |
| Effect sizes & diagnostics | `compute_effect_sizes = true`, `heteroscedasticity_test = false` |
| Post-hoc multiple comparisons | **None** by default; opting in (all pairs on a target factor, vs. control, or selected pairs) defaults to **Holm–Bonferroni** across `two_factor_families` (threshold `0.05`; Tukey HSD, Dunnett, and Holm–Šídák one choice away) |

### References & verification

- **References:** Searle (1987); Maxwell, Delaney, & Kelley (2017); Greenhouse & Geisser (1959); Huynh & Feldt (1976); Lecoutre (1991); Zar (2010); Lindstrom & Bates (1988); Pinheiro & Bates (1996); Kenward & Roger (1997); Fai & Cornelius (1996); Gelman & Stern (2006).
- **Verification:** Verified against R (`aov`, `lm`, `nlme::lme`, `nlme::gls`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `two_way_anova` (preferred), `factorial_anova`, or `three_way_anova`.
- **Design & model options:** `three_way` (default `false`), `three_way_rm_factors` (`[factor1_rm, factor2_rm, row_rm]`), `multifactor_columns`, `response_column`, `max_interaction_order`, `ss_type` (`type_iii` default, `type_i`), `repeated_measures` (`none`, `column_factor_matched`, `row_factor_matched`, `both_factors_matched`), and `sphericity_correction` (`none`, `greenhouse_geisser`, `huynh_feldt`; defaults to `greenhouse_geisser` for new repeated-measures analyses created via GUI or shorthand commands and `none` for between-subjects designs; partial raw JSON specs omitting `sphericity_correction` default to `none` for backwards compatibility with saved projects).
- **Choosing the terms:** `formula` lists the terms to fit, and `max_interaction_order` leaves out the higher-order interactions. Classical repeated-measures ANOVA always fits every interaction. On a **Grouped** table, a new matched analysis that asks for fewer terms is therefore fitted as a REML mixed-effects model with exactly those terms, whether or not `sphericity_correction` is `none`. The sphericity setting changes only the correction, never the model. If you name a correction, classical ANOVA is used: a `formula` it cannot fit is refused, and a lower `max_interaction_order` is replaced by the full model with a note on the result.
- **REML & diagnostics options:** `mixed_effects_reml`, `fit_reml_on_missing` (default `true` for REML), `reml_zero_variance_policy` (`bound_at_zero`, `drop_zero_random_term`, `unbounded`, `legacy_fallback`), `df_method` (`kenward_roger`, `satterthwaite`), `residual_covariance` (`compound_symmetry`, `unstructured`, `ar1`), `heteroscedasticity_test`, and `emit_consolidated_data_tab`.
- **Post-hoc options:** `compute_effect_sizes`, `multiplicity` (see [Statistical analyses reference](../analyses.md)), `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, `selected_pairs`, `control_factor` (`0` = row, `1` = column), `all_pairs_factor` (optional single target factor for all-pairs simple effects), and `comparison_family_mode` (`standard`, `per_slice_families`, `two_factor_families`, `cells_differing_by_one_factor`, `single_grand_family`, `preselected_pairs`).
- **Full wire schema:** See [Analysis Registry: `factorial-anova`](../registry/tables.html#analysis-kind-factorial-anova) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Multiple row-wise *t*-tests and nonparametric tests {#analysis-multiple-row-t-tests}

### Overview & when to use

Use this analysis to run a separate independent or paired two-group comparison on every row of a table while controlling multiplicity across all testable rows. Open it from **Analyze › Analyze…** under **Grouped**. Typical uses include screening experiments, independent cross-sectional dose or time tables, and volcano plots.

For repeated serial measurements on the same subjects over time, prefer per-subject summary measures (such as AUC or growth slope) or a repeated-measures/mixed model rather than separate tests at each time point.

The analysis works with **Grouped**, **XY**, **Column** (as paired blocks of replicate columns), and **Multiple Variables** tables. You can choose:

- **Parametric tests:** Unpaired Student's *t* (pooled variance) or Welch–Satterthwaite *t*, or paired *t*.
- **Lognormal and ratio tests:** Unpaired/Welch *t* tests on log-transformed values or paired *t* tests on log ratios, reporting back-transformed geometric mean ratios.
- **Nonparametric tests:** Mann–Whitney *U* (unpaired) or Wilcoxon signed-rank (paired).
- **Multiplicity control:** Any supported FWER or FDR procedure listed in [Statistical analyses reference](../analyses.md).

### Reported outputs & interpretation

Results appear on the **Summary** and **Multiple Comparisons** tabs:

- **Standard mode:** Per-row group means, mean difference with confidence interval, test statistic, df, raw *P* value, adjusted *P* or *q* value, and discovery flag.
- **Lognormal and ratio-paired modes:** Per-row geometric means, geometric mean ratio with confidence interval, log difference, test statistic, df, raw and adjusted *P* or *q* values, and discovery flag.

See [Analysis Registry: `multiple-row-t-tests`](../registry/tables.html#analysis-kind-multiple-row-t-tests) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Tested vs. skipped rows:** The checklist reports how many rows were tested, how many were skipped (too few replicates or zero variance), and whether the chosen multiplicity method controls FWER or FDR.
- **Raw replicates required:** [Pre-summarized subcolumns](../tables.md#subcolumn-modes) are rejected because each row requires individual replicates.
- **Lognormal positivity:** Lognormal and ratio-paired modes require strictly positive values.
- **Column table layout:** Splitting a Column table into groups requires at least 4 selected columns, and an even number of columns when paired.

### Defaults {#multiple-row-t-tests-defaults}

| Setting | Default |
|---|---|
| Test kernel | Unpaired parametric Welch–Satterthwaite *t* (`paired = false`, `nonparametric = false`, `assume_equal_sd = false` for new analyses; `lognormal_mode = none`) |
| Multiplicity control | **Benjamini–Hochberg FDR** ($Q = 0.05$), reporting confidence intervals |

### References & verification

- **References:** Benjamini & Hochberg (1995); Benjamini & Yekutieli (2001); Benjamini, Krieger & Yekutieli (2006); Dunn (1961); Fisher (1935); Hochberg (1988); Holland & Copenhaver (1987); Holm (1979); Hommel (1988); Sarkar & Chang (1997); Sarkar (1998); Wright (1992); Šídák (1967).
- **Verification:** Verified against R and statsmodels multiple-testing reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `multiple_row_t_tests` (preferred), `stats.multiple_row_t_tests`, `multiple_row_tests`, or `multiple_t_tests`.
- **Key options:** `paired` (default `false`), `nonparametric` (default `false`), `lognormal_mode` (`none`, `lognormal`, `ratio_paired`), `assume_equal_sd` (default `false` for new analyses — Welch–Satterthwaite *t*, unpaired parametric only; partial raw JSON specs omitting `assume_equal_sd` default to `true` for backwards compatibility with saved projects), `multiplicity` (see [Statistical analyses reference](../analyses.md)), `threshold` (default `0.05`), `report_confidence_intervals`, and `control_column`.
- **Full wire schema:** See [Analysis Registry: `multiple-row-t-tests`](../registry/tables.html#analysis-kind-multiple-row-t-tests) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
