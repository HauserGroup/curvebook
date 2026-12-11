# Grouped & multifactor analyses

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Two-way, three-way, and multifactor ANOVA / AR(1) REML mixed-effects models, and multiple row-wise tests — matching the **Grouped** group in **Analyze › Analyze…**. Shared settings (`confidence_level`, `multiplicity`, `selected_data_sets`) are documented in [Statistical analyses reference](../analyses.md).

---

## Two-way, three-way, and multifactor ANOVA / REML {#analysis-factorial-anova}

This analysis fits fixed-effects or repeated-measures factorial linear models, and REML mixed models, for two-way designs, three-way $2 \times 2 \times K$ designs (Grouped tables), and $N$-way multifactor designs (Multiple Variables tables). It reports Type I or Type III sums of squares, tests of interactions, and post-hoc tests of simple or main effects. It works with Grouped and Multiple Variables tables (see [Analysis Registry: `factorial-anova`](../registry/tables.html#analysis-kind-factorial-anova)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `two_way_anova` (the preferred name), `factorial_anova`, or `three_way_anova`.
- **Options and defaults:**
  - `three_way`: boolean (default `false`). A three-way analysis needs 4 grouped columns that encode the $2 \times 2$ factors, with $K$ rows. The optional `three_way_rm_factors` (`[factor1_rm, factor2_rm, row_rm]`) marks which factors are repeated measures.
  - `multifactor_columns` and `response_column`: the indices of the factor and outcome columns in a Multiple Variables table.
  - `max_interaction_order`: the highest order of interaction to include (for example, `2` or `3`).
  - `ss_type`: `type_iii` (default; marginal SS, suited to unbalanced designs) or `type_i` (sequential SS).
  - `repeated_measures`: `none` (default), `column_factor_matched`, `row_factor_matched`, or `both_factors_matched`. Repeated-measures factors receive Greenhouse–Geisser and Huynh–Feldt sphericity corrections.
  - Mixed effects and diagnostics:
    - Set `mixed_effects_reml` to fit a REML model. In REML fits, `fit_reml_on_missing` defaults to `true`.
    - `reml_zero_variance_policy`: `bound_at_zero` (default), `drop_zero_random_term`, `unbounded`, or `legacy_fallback`.
    - `df_method`: `kenward_roger` (default) or `satterthwaite`.
    - `residual_covariance`: `compound_symmetry` (default), `unstructured`, or `ar1` (first-order autoregressive REML).
    - The optional `heteroscedasticity_test` adds a tab reporting the Spearman rank correlation between fitted cell means and absolute residuals $|y - \hat{y}|$ for `HomoscedasticityPlot`. `emit_consolidated_data_tab` exports the reshaped data.
  - `compute_effect_sizes`, `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, `selected_pairs`, `control_factor` (`0` = row factor, `1` = column factor for two-way control-versus-all or selected-pairs families), and `comparison_family_mode` (`standard`, `per_slice_families`, `two_factor_families`, `cells_differing_by_one_factor`, `single_grand_family`, or `preselected_pairs`).
- **Reported outputs:**
  - **ANOVA Table** (`factorial-anova`): main effects, interactions, and subject and residual terms, with SS, df, MS, $F$ (or the Kenward–Roger $F^*$), *P*, and partial $\eta^2$ and $\eta^2$.
  - **Diagnostics** (`rm-sphericity`): the Greenhouse–Geisser and Huynh–Feldt $\varepsilon$ for each repeated-measures factor.
  - **Parameters and CIs** and **Covariance Matrix**: REML variance components and the estimated `unstructured` or `ar1` covariance and correlation matrices.
  - **Multiple Comparisons:** simple-effect and main-effect pairwise, control-versus-all, or selected-pairs comparisons (targeting `control_factor` with `control_column` or `selected_pairs` when specified).
- **Diagnostic checks:** The checklist reports normality and variance checks on cells and residuals, sphericity $\varepsilon$ against its thresholds, REML boundary and convergence warnings, empty levels that were dropped, and notes on missing cells.
- **Edge cases and limits:**
  - Pre-summarized subcolumns on Grouped tables are always rejected, because the analysis needs raw observations.
  - Empty or fully excluded levels are removed before Type III coding.
  - Split-plot two-way repeated-measures designs (`row_factor_matched` or `column_factor_matched`) with unequal between-subject group sizes and complete within-subject observations use classical split-plot RM ANOVA. They run separate between- and within-subject error strata with pooled within-group sphericity, upgrading to mixed-effects REML only when within-subject observations are missing (`fit_reml_on_missing: true`) or when REML or unstructured covariance is requested.
  - When the covariance is under-observed or not positive definite, the `unstructured` model falls back to `compound_symmetry` and records the reason.
  - With `fit_reml_on_missing: false`, missing repeated-measures cells cause an error.
- **References and verification:**
  - References: Searle (1987); Maxwell, Delaney, & Kelley (2017); Greenhouse & Geisser (1959); Huynh & Feldt (1976); Lecoutre (1991); Zar (2010); Lindstrom & Bates (1988); Pinheiro & Bates (1996); Kenward & Roger (1997); Fai & Cornelius (1996).
  - Verified against: `R 4.6.1` (`aov`, `lm`, `nlme::lme`, `nlme::gls`) ([verification overview](../../evidence/overview.md)).

---

## Multiple row-wise *t*-tests and nonparametric tests {#analysis-multiple-row-t-tests}

This analysis runs a separate independent or paired two-group comparison on every row of a table. Typical uses are screening experiments, independent cross-sectional dose/time tables, and volcano plots (for repeated serial measurements on the same subjects over time, prefer per-subject summary measures such as AUC or growth slope, or a repeated-measures/mixed model, rather than separate tests at each time point). Multiplicity is controlled across all testable rows by an FWER or FDR method. The analysis works with Grouped, XY, Column (as paired blocks of replicate columns), and Multiple Variables tables (see [Analysis Registry: `multiple-row-t-tests`](../registry/tables.html#analysis-kind-multiple-row-t-tests)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `multiple_row_t_tests` (the preferred name), `stats.multiple_row_t_tests`, `multiple_row_tests`, or `multiple_t_tests`.
- **Options and defaults:**
  - `paired`: boolean (default `false`). A paired analysis needs matched subcolumns on Grouped and XY tables, or an even number ($\ge 4$) of selected columns on Column tables.
  - `nonparametric`: boolean (default `false`). When `true`, each row is tested with the Mann–Whitney $U$ test or the Wilcoxon signed-rank test.
  - `lognormal_mode`: `none` (default), `lognormal` (unpaired or Welch *t* tests on log-transformed values in each row), or `ratio_paired` (paired *t* tests on log ratios in each row). The lognormal modes require strictly positive data and report back-transformed geometric mean ratios.
  - `assume_equal_sd`: boolean. `true` (the default) uses Student's pooled variance; `false` uses Welch–Satterthwaite. It applies only to unpaired parametric tests.
  - `multiplicity` (`benjamini_hochberg_fdr` / `BH` / `fdr`, `two_stage_bky_fdr`, `benjamini_yekutieli_fdr` / `BY`, `holm_bonferroni` / `holm`, `hochberg`, `hommel`, `holm_sidak`, `bonferroni`, `sidak`, `fisher_lsd`, or `none`), `threshold` (default `0.05`), `report_confidence_intervals`, and `control_column`.
- **Reported outputs:**
  - **Summary** and **Multiple Comparisons** (`multiple-row-comparisons`): for each row in standard mode, `Mean (A)`, `Mean (B)`, `Difference (A - B)`, `Statistic`, `df`, `Raw P`, `Adjusted P / q`, and `Significant`. In `lognormal` and `ratio_paired` modes, the table reports the geometric means, geometric mean ratio, `conf% CI of Ratio`, and log difference alongside the test statistic, `df`, raw and adjusted *P* or *q* values, and `Significant`.
- **Diagnostic checks:** The checklist reports how many rows were tested and how many were skipped (too few replicates, or zero variance). It also states which error-rate family the chosen method controls (`FWER` or `FDR`).
- **Edge cases and limits:** [Pre-summarized subcolumns](../tables.md#subcolumn-modes) are always rejected with `insufficient_data`, because each row needs raw replicates. When a Column table is split into groups, at least 4 columns must be selected, and the count must be even when `paired: true`.
- **References and verification:**
  - References: Benjamini & Hochberg (1995); Benjamini & Yekutieli (2001); Benjamini, Krieger & Yekutieli (2006); Dunn (1961); Fisher (1935); Hochberg (1988); Holland & Copenhaver (1987); Holm (1979); Hommel (1988); Sarkar & Chang (1997); Sarkar (1998); Wright (1992); Šídák (1967).
  - Verified against: `R 4.6.1` and `statsmodels 0.15.0` (`multipletests(method="fdr_tsbky")`) ([verification overview](../../evidence/overview.md)).
