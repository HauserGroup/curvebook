# Contingency, proportions & stratified tables

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Contingency tables, Fisher/chi-square tests, odds and risk ratios, rater agreement, parts-of-whole exact binomial tests, and Cochran–Mantel–Haenszel stratified 2 × 2 × K tests — matching the **Contingency** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Contingency, proportions, odds/risk ratios, and agreement {#analysis-contingency}

### Overview & when to use

Use this analysis to evaluate tables of categorical counts. Open it from **Analyze › Analyze…** under **Contingency**. It tests independence, exact association in $2 \times 2$ tables, trends across ordered proportions, discordance between paired observations, rater agreement, and goodness of fit against expected proportions.

Supported methods depend on the table type:

- **Contingency tables** support all methods:
  - Pearson's chi-square test (with optional Yates continuity correction for $2 \times 2$ tables) and the likelihood-ratio $G^2$ test.
  - Fisher's exact test (exact hypergeometric for $2 \times 2$ tables; for $R \times C$ tables, a Freeman–Halton *P* value estimated from 10,000 Monte Carlo tables with a fixed seed, so repeated runs agree).
  - Barnard's unconditional exact $2 \times 2$ test (Suissa–Shuster pooled-variance score ordering maximized over $\pi \in [0, 1]$).
  - Cochran–Armitage test for trend ($2 \times C$ or $R \times 2$ tables) and McNemar's test for paired proportions ($2 \times 2$ tables).
  - Cohen's $\kappa$ for square $k \times k$ tables (unweighted, linear, or quadratic weighting) and Fleiss's $\kappa$ for $N \times k$ multi-rater tables.
  - Exact binomial test against a null proportion $p_0 \in (0, 1)$ (default `0.5`).
- **Parts of Whole tables** support Pearson's chi-square goodness-of-fit test (without Yates continuity correction, against uniform $1/k$ or custom expected proportions), likelihood-ratio $G^2$, and exact binomial tests.
- **Column tables** support the exact binomial test.

Optional effect-size and diagnostic-accuracy modules report the odds ratio (Baptista–Pike CI), relative risk (Koopman score CI), risk difference (Newcombe Wilson-score CI), Altman's number needed to treat (NNT), sensitivity, specificity, PPV, NPV (Wilson CIs), and $\phi$ and Cramér's $V$ (noncentral-$\chi^2$ CIs).

### Reported outputs & interpretation

Results appear across **Summary**, **Parameters and CIs**, and **Diagnostics** tabs:

- **Test statistics and *P* values:** $\chi^2$, $G^2$, $z$, $\kappa$, $\phi$, Cramér's $V$, and exact or asymptotic *P* values.
- **Effect sizes and diagnostic accuracy:** Odds ratio, relative risk, risk difference, NNT, sensitivity, specificity, PPV, and NPV with their confidence intervals.
- **Binomial intervals:** Clopper–Pearson, Wilson, and Agresti–Coull confidence intervals for proportions.

See [Analysis Registry: `contingency`](../registry/tables.html#analysis-kind-contingency) for the complete table, tab, and linkable scalar catalog.

### Assumptions, diagnostics & edge cases

- **Expected-count & percentages-as-counts checks:** The diagnostic checklist applies Cochran's rule, flagging expected cell counts below 5 or below 1, and notes sparse cells. When every row or every column of a contingency table sums to `100`, CurveBook emits a warning flagging that percentages may have been entered instead of raw observation counts (contingency tests require raw counts so sample size and variance are accurate).
- **Zero margins:** Rows and columns that are entirely zero are removed before association tests and noted in the checklist. If the remaining table is smaller than $2 \times 2$, the analysis returns an error.
- **Count validation:** Non-integer and negative counts are rejected.
- **Degenerate cases:** The checklist flags a degenerate kappa ($p_e = 1$). The Cochran–Armitage test omits its statistic when the table is not $2 \times C$ or $R \times 2$ or when the variance is zero.
- **Open intervals:** When the Koopman search cannot bracket a bound of the relative-risk interval, that bound is reported as open.

### Defaults {#contingency-defaults}

| Setting | Default |
|---|---|
| Primary method | Pearson chi-square without Yates correction (`pearson_chi_square`, `yates_continuity = false`) |
| Diagnostic accuracy CIs | Wilson score interval (`diagnostic_ci_method = wilson`; exact `clopper_pearson` available) |
| Cohen's kappa weighting | Unweighted (`weighting = unweighted`) |
| Exact binomial null proportion | `null_proportion = 0.5` |
| Parts-of-whole expected proportions | Discrete uniform $1 / k$ (`expected_proportions` omitted) |
| Optional modules | `compute_odds_and_risk_ratios = false`, `compute_sensitivity_specificity = false`, `compute_phi_and_cramers_v = false` |

### References & verification

- **References:** Pearson (1900); Yates (1934); Wilks (1938); Fisher (1935); Freeman & Halton (1951); Barnard (1945/1947) & Suissa & Shuster (1985); Cochran (1954) & Armitage (1955); McNemar (1947); Baptista & Pike (1977); Koopman (1984); Newcombe (1998); Altman (1998); Clopper & Pearson (1934) & Sterne (1954); Wilson (1927); Agresti & Coull (1998); Cohen (1960, 1968); Fleiss (1971); Fleiss, Cohen & Everitt (1969); Fleiss, Nee & Landis (1979).
- **Verification:** Verified against R, statsmodels, and published exact hypergeometric and binomial benchmarks ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `contingency` (preferred), `chi_square`, `fisher_exact`, `barnard_exact`, `stats.barnard_exact`, `cohen_kappa`, `kappa`, `fleiss_kappa`, `exact_binomial`, or `binomial`.
- **Key options:** `method` (`pearson_chi_square`, `likelihood_ratio_g2`, `fisher_exact`, `barnard_exact`, `cochran_armitage_trend`, `mcnemar_paired`, `cohen_kappa`, `fleiss_kappa`, `exact_binomial`), `yates_continuity`, `weighting` (`unweighted`, `linear`, `quadratic`), `null_proportion` (default `0.5`), `compute_odds_and_risk_ratios`, `compute_sensitivity_specificity`, `compute_phi_and_cramers_v`, and `expected_proportions`.
- **Full wire schema:** See [Analysis Registry: `contingency`](../registry/tables.html#analysis-kind-contingency) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Stratified 2 × 2 × K Cochran–Mantel–Haenszel test {#analysis-cochran-mantel-haenszel}

### Overview & when to use

Use the Cochran–Mantel–Haenszel (CMH) test to evaluate conditional independence between a binary exposure and a binary outcome across $K \ge 1$ stratified $2 \times 2$ tables (such as clinical trial centers, age brackets, or experimental blocks). Open it from **Analyze › Analyze…** under **Contingency**.

The analysis estimates the pooled common Mantel–Haenszel odds ratio with a Robins–Breslow–Greenland confidence interval and tests homogeneity of odds ratios across strata using the Breslow–Day and Tarone procedures. It works with **Contingency** tables ($K$ stratum rows $\times$ 4 count columns) and **Multiple Variables** tables (binary exposure, binary outcome, stratum, and an optional count column).

### Reported outputs & interpretation

- **CMH Summary:** Both the 0.5 continuity-corrected and uncorrected CMH $\chi^2$ statistics ($1\text{ df}$) and two-sided *P* values, the common Mantel–Haenszel odds ratio $\widehat{\text{OR}}_{\text{MH}}$ with its Robins–Breslow–Greenland confidence interval, and the Breslow–Day and Tarone-adjusted homogeneity $\chi^2$ ($K_{\text{eff}} - 1\text{ df}$) and *P* values.
- **Per-Stratum 2×2 Tables:** Stratum counts ($a_k, b_k, c_k, d_k$), stratum total $N_k$, expected count $E(a_k)$, hypergeometric variance $V(a_k)$, stratum odds ratio, and Mantel–Haenszel fitted cell count $\hat{a}_k$.

See [Analysis Registry: `cochran-mantel-haenszel`](../registry/tables.html#analysis-kind-cochran-mantel-haenszel) for linkable scalar keys.

### Assumptions, diagnostics & edge cases

- **Effect modification warning:** The checklist warns when stratum odds ratios show significant heterogeneity ($P_{\text{Tarone}} < \alpha$), so you do not over-interpret a pooled common odds ratio when effect modification is present.
- **Count and stratum handling:** Non-integer and negative counts are rejected. Completely empty strata (total count 0) are skipped; non-empty zero-margin strata are retained as non-informative without dividing by zero.
- **Zero pooled variance:** If the pooled hypergeometric variance across all strata equals zero, the analysis returns a zero-variance error.
- **Homogeneity test limits:** Breslow–Day and Tarone tests are omitted when fewer than two strata have strictly positive fitted cells or when the pooled common odds ratio is 0 or undefined.

### Defaults {#cmh-defaults}

| Setting | Default |
|---|---|
| Continuity correction | Enabled (`continuity_correction = true`; both corrected and uncorrected CMH statistics are always reported) |
| Multiple Variables column roles | Auto-selected when omitted (`exposure_column`, `outcome_column`, `stratum_column`, optional `count_column`) |

### References & verification

- **References:** Mantel & Haenszel (1959); Breslow & Day (1980); Tarone (1985); Robins, Breslow & Greenland (1986).
- **Verification:** Verified against R (`mantelhaen.test`) continuity-corrected and uncorrected reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `cmh` (preferred), `cochran_mantel_haenszel`, `mantel_haenszel`, `stratified_contingency`, or `stats.cmh`.
- **Key options:** `continuity_correction` (boolean, default `true`; selects which CMH statistic is emphasized in the headline scalar and checklist while always reporting both), plus optional 0-based Multiple Variables indices `exposure_column`, `outcome_column`, `stratum_column`, and `count_column` (inferred automatically when omitted).
- **Full wire schema:** See [Analysis Registry: `cochran-mantel-haenszel`](../registry/tables.html#analysis-kind-cochran-mantel-haenszel) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
