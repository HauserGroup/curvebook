# Contingency, proportions & stratified tables

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Contingency tables, Fisher/chi-square tests, odds and risk ratios, rater agreement, parts-of-whole exact binomial tests, and Cochran–Mantel–Haenszel stratified 2 × 2 × K tests — matching the **Contingency** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Contingency, proportions, odds/risk ratios, and agreement {#analysis-contingency}

This analysis evaluates tables of categorical counts. It tests independence, exact association in $2 \times 2$ tables, trends across ordered proportions, and discordance between paired observations. It also measures agreement between raters and tests proportions for goodness of fit. Which methods are available depends on the table type:

- Contingency tables support every method.
- Parts of Whole tables support `pearson_chi_square` (without Yates continuity correction), `likelihood_ratio_g2`, and `exact_binomial`.
- Column tables support `exact_binomial` only.

See [Analysis Registry: `contingency`](../registry/tables.html#analysis-kind-contingency).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `contingency` (the preferred name), `chi_square`, `fisher_exact`, `barnard_exact`, `stats.barnard_exact`, `cohen_kappa`, `kappa`, `fleiss_kappa`, `exact_binomial`, or `binomial`.
- **Options and defaults:**
  - `method` selects the test:
    - `pearson_chi_square` (with the boolean `yates_continuity` for $2 \times 2$ tables) or `likelihood_ratio_g2`.
    - `fisher_exact`: exact for $2 \times 2$ tables; for $R \times C$ tables, the Freeman–Halton test by network algorithm or by reproducible Monte Carlo.
    - `barnard_exact`: the unconditional $2 \times 2$ test using Suissa–Shuster pooled-variance score ordering, maximized over $\pi \in [0, 1]$.
    - `cochran_armitage_trend` ($2 \times C$ or $R \times 2$) or `mcnemar_paired` ($2 \times 2$).
    - `cohen_kappa` (square $k \times k$ tables; `weighting` is `unweighted`, `linear`, or `quadratic`) or `fleiss_kappa` ($N \times k$).
    - `exact_binomial` (`null_proportion` $p_0 \in (0, 1)$, default `0.5`).
  - `compute_odds_and_risk_ratios`: the Baptista–Pike CI of the odds ratio, the Koopman score CI of the relative risk, the Newcombe Wilson-score CI of the risk difference, and Altman's NNT.
  - `compute_sensitivity_specificity`: sensitivity, specificity, PPV, and NPV with Wilson CIs.
  - `compute_phi_and_cramers_v`: $\phi$ and Cramér's $V$ with noncentral-$\chi^2$ CIs.
  - `expected_proportions`: optional non-negative weights for a goodness-of-fit test on a Parts of Whole table. The weights are normalized internally; when unset, each category is expected with proportion $1/k$.
- **Reported outputs:**
  - **Summary** (`contingency-main`, `parts-gof`, `contingency-kappa`), **Parameters and CIs** (`contingency-ratios`, `contingency-mcnemar`, and others), and **Diagnostics**. Together these report the test statistics ($\chi^2, G^2, z, \kappa, \phi, V$); exact or asymptotic *P* values; the OR, RR, RD, and NNT and the accuracy measures with their CIs; and the Clopper–Pearson, Wilson, and Agresti–Coull binomial intervals.
- **Diagnostic checks:** The checklist applies Cochran's rule for expected counts (flagging expected counts $< 5$ or $< 1$), warns when rows or columns with all-zero margins are removed, checks for a degenerate kappa ($p_e = 1$), and notes sparse cells.
- **Edge cases and limits:**
  - Rows and columns that are entirely zero are removed before the association tests. If the remaining table is smaller than $2 \times 2$, the analysis fails with an error.
  - Non-integer or negative counts fail validation.
  - The Cochran–Armitage test reports no statistic for tables that are not $2 \times C$ or $R \times 2$, or when the variance is zero.
  - When the Koopman search cannot bracket a bound of the RR interval, that bound is reported as open.
- **References and verification:**
  - References: Pearson (1900); Yates (1934); Wilks (1938); Fisher (1935); Freeman & Halton (1951); Barnard (1945/1947) & Suissa & Shuster (1985); Cochran (1954) & Armitage (1955); McNemar (1947); Baptista & Pike (1977); Koopman (1984); Newcombe (1998); Altman (1998); Clopper & Pearson (1934) & Sterne (1954); Wilson (1927); Agresti & Coull (1998); Cohen (1960, 1968); Fleiss (1971); Fleiss, Cohen & Everitt (1969); Fleiss, Nee & Landis (1979).
  - Verified against: `R 4.6.1`, `statsmodels 0.15.0` (`cohens_kappa`), and published exact hypergeometric and binomial benchmarks ([statistics evidence](../../evidence/statistics.md)).

---

## Stratified 2 × 2 × K Cochran–Mantel–Haenszel test {#analysis-cochran-mantel-haenszel}

The Cochran–Mantel–Haenszel (CMH) analysis evaluates conditional independence between a binary exposure and a binary outcome across $K \ge 1$ stratified $2 \times 2$ tables (such as clinical trial centers, age brackets, or experimental blocks), estimates the pooled common Mantel–Haenszel odds ratio with a Robins–Breslow–Greenland confidence interval, and tests homogeneity of odds ratios across strata via the Breslow–Day and Tarone procedures. It works with Contingency tables ($K$ stratum rows $\times$ 4 count columns `[a, b, c, d]`) and Multiple Variables tables (`exposure`, `outcome`, `stratum`, and optional `count` column) (see [Analysis Registry: `cochran-mantel-haenszel`](../registry/tables.html#analysis-kind-cochran-mantel-haenszel)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `cmh` (the preferred name), `cochran_mantel_haenszel`, `mantel_haenszel`, `stratified_contingency`, or `stats.cmh`.
- **Options and defaults:**
  - `continuity_correction`: boolean (default `true`). Selects whether the primary checklist and headline scalar emphasize the 0.5 continuity-corrected CMH $\chi^2$ statistic or the uncorrected statistic; both values and their two-sided $P$ values are always reported in the summary tab.
  - `exposure_column`, `outcome_column`, `stratum_column`, `count_column`: optional zero-based column indices for Multiple Variables tables (inferred automatically from binary categorical columns and optional numeric count column when omitted).
- **Reported outputs:**
  - **CMH Summary** (`cmh-summary`): continuity-corrected and uncorrected CMH $\chi^2$ ($1\text{ df}$) and $P$ values, common Mantel–Haenszel odds ratio $\widehat{\text{OR}}_{\text{MH}}$ with Robins–Breslow–Greenland `(1 - alpha)` confidence interval, and both Breslow–Day and Tarone-adjusted homogeneity $\chi^2$ ($K_{\text{eff}} - 1\text{ df}$) and $P$ values.
  - **Per-Stratum 2×2 Tables** (`cmh-strata`): stratum counts $a_k, b_k, c_k, d_k$, stratum total $N_k$, expected count $E(a_k)$, hypergeometric variance $V(a_k)$, stratum odds ratio, and Mantel–Haenszel fitted cell count $\hat{a}_k$.
  - **Scalars:** `CMH chi-square`, `CMH P`, `CMH chi-square (continuity-corrected)`, `CMH P (continuity-corrected)`, `CMH chi-square (uncorrected)`, `CMH P (uncorrected)`, `Common OR (Mantel-Haenszel)`, `SE(ln Common OR)`, `Common OR CI lower`, `Common OR CI upper`, `Breslow-Day chi-square`, `Breslow-Day-Tarone chi-square`, `Breslow-Day df`, `Breslow-Day P`, `Breslow-Day-Tarone P`, `Strata`, and `Total N`.
- **Diagnostic checks:** The checklist flags significant heterogeneity of odds ratios across strata ($P_{\text{Tarone}} < \alpha$) as a warning so users do not over-interpret a pooled common odds ratio when effect modification is present.
- **Edge cases and limits:**
  - Non-integer or negative cell counts are rejected. Completely empty strata (total count 0) are skipped; non-empty zero-margin strata are retained in the stratum table as non-informative without dividing by zero. If pooled hypergeometric variance across all strata equals zero, the analysis returns a clear zero-variance error.
  - Breslow–Day and Tarone homogeneity tests are omitted when fewer than two strata have strictly positive fitted cells (including when only one informative stratum is available) or when the pooled common odds ratio is 0 or undefined.
- **References and verification:**
  - References: Mantel & Haenszel (1959); Breslow & Day (1980); Tarone (1985); Robins, Breslow & Greenland (1986).
  - Verified against: `R 4.6.1` `mantelhaen.test(..., correct = TRUE/FALSE)` reference oracles ([statistics evidence](../../evidence/statistics.md)).
