# Survival & competing-risks analyses

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Kaplan–Meier survival curves, log-rank and Gehan–Breslow–Wilcoxon tests, Cox proportional hazards, RMST, and Aalen–Johansen competing-risks cumulative incidence with Gray's test — matching the **Survival** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Survival analysis (Kaplan–Meier and Cox PH) {#analysis-survival}

Kaplan–Meier estimates time-to-event survival curves and compares cohorts with the log-rank, Gehan–Breslow–Wilcoxon, or trend tests and with hazard ratios. Cox proportional hazards regression, $h(t | X) = h_0(t)\exp(X \beta)$, models several predictors at once and checks the proportional-hazards assumption with Schoenfeld residuals. Table support depends on the method:

- `kaplan_meier` works with Survival tables, and with Multiple Variables tables through `mv_time_column`, `mv_status_column`, and the optional `mv_group_column`.
- `cox_ph` works with Multiple Variables tables through `time_column`, `status_column`, and `predictor_columns`.

See [Analysis Registry: `survival`](../registry/tables.html#analysis-kind-survival).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kaplan_meier` (the preferred name), `survival`, `log_rank`, `cox_ph`, or `cox`.
- **Options and defaults:**
  - Kaplan–Meier:
    - Tests: turn on `log_rank_mantel_cox`, `gehan_breslow_wilcoxon`, or `trend_test` (the Tarone 1975 1-df trend test, for $\ge 3$ cohorts).
    - Confidence bands: `asymmetrical_greenwood_ci` chooses between Kalbfleisch–Prentice $\ln(-\ln S(t))$ bounds, which stay within $[0, 1]$ (the default), and symmetric linear Greenwood bounds.
    - Coding and comparisons: `event_code`, `censored_code`, `treat_other_as`, `ratio_median_ci` (boolean, default `false`; when `true` on a 2-cohort table, emits the `km-median-ratio` tab comparing the median survival ratio with CI), `compute_rmst` (boolean, default `false`; computes Restricted Mean Survival Time over $[0, \tau]$ with between-group RMST differences and ratios), `rmst_horizon` (optional positive finite $\tau$; defaults to the smallest cohort's largest follow-up time), `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, and `selected_pairs`. To estimate median follow-up manually by reverse Kaplan–Meier, swap `event_code` and `censored_code`.
    - On Multiple Variables tables, set `mv_time_column`, `mv_status_column`, and `mv_group_column`.
  - Cox PH:
    - Model: `time_column`, `status_column`, `predictor_columns`, `reference_levels`, and `formula` (interaction and transform terms).
    - Fitting: `tie_method` (`efron` by default, `breslow`, or `exact`) and `ci_method` (Wald or profile-likelihood CIs).
    - Extras: the optional `nested_comparison` (a likelihood-ratio test against a nested Cox model), `covariate_profiles` (survival curves for user-defined covariate profiles), and `emit_cox_snell_residuals`.
    - Coding: `event_code`, `censored_code`, and `treat_other_as`.
- **Reported outputs:**
  - Kaplan–Meier:
    - **Summary** (`km-summary`): median survival with Brookmeyer–Crowley (1982) CIs, and the numbers of subjects, events, and censored observations. When `ratio_median_ci` is `true` across two cohorts, **Median Ratio** (`km-median-ratio`) reports the ratio of median survival times and its CI.
    - **Number at Risk**.
    - **Model Comparison**: $\chi^2$, $\text{df}$, and $P$ for the log-rank, Gehan–Breslow–Wilcoxon, and trend tests.
    - **Parameters and CIs** (`hazard-ratio`): Log-rank (O/E), Mantel–Haenszel, and Peto one-step hazard ratios with CIs.
    - **Multiple Comparisons** (`survival-pairwise`, for $\ge 3$ cohorts), **Restricted Mean Survival Time (RMST)** (`km-rmst`, when `compute_rmst` is `true`: horizon $\tau$, per-group RMST with Greenwood-type SE and Wald CI, and pairwise RMST differences and log-scale delta-method RMST ratios with CIs and *P* values), and step-curve overlays.
  - Cox PH:
    - **Parameters and CIs** (`cox-ph`): $\hat{\beta}_j$, SE, Wald $z$ and $P$, the hazard ratio $\exp(\hat{\beta}_j)$ with its delta-method SE and its Wald or profile-likelihood CI, and the likelihood-ratio omnibus $\chi^2$.
    - **Covariance Matrix** (`cox-covariance`, with the parameter correlation matrix).
    - **Baseline Survival**: $H_0(t)$ and $S_0(t)$ evaluated at the covariate means.
    - **Covariate Profile Survival** (`cox-profile-survival`, with `cox_profile:{idx}` overlays).
    - **Model Comparison** (the nested likelihood-ratio test) and **Log-Minus-Log** ($\ln(-\ln \hat{S}(t))$ diagnostic curves).
    - **Residuals**: Schoenfeld, martingale, and deviance residuals, `cox-covariate-residuals`, and `cox-snell-residuals`, together with Harrell's $C$-index and the Grambsch–Therneau tests of proportional hazards based on Schoenfeld residuals.
- **Diagnostic checks:** The checklist reports the Schoenfeld proportional-hazards *P* values, low event counts, and Harrell's $C$-index. For Cox PH it warns about monotone likelihood (separation) and collinearity. In those cases the unstable Wald SEs and CIs are suppressed, but the omnibus likelihood-ratio *P* value is kept.
- **Edge cases and limits:**
  - Negative times and invalid censoring codes fail validation.
  - When either arm has no events, the O/E and Mantel–Haenszel hazard ratios cannot be estimated. When $S(t)$ never falls below the required level, the upper Brookmeyer–Crowley bound of the median stays open.
  - Under monotone separation, the Cox fit stops and reports a non-converged status instead of returning diverging estimates.
- **References and verification:**
  - References: Kaplan & Meier (1958); Greenwood (1926); Kalbfleisch & Prentice (2002); Brookmeyer & Crowley (1982); Klein & Moeschberger (2003), Royston & Parmar (2013) & Uno et al. (2014) (RMST); Mantel (1966) & Mantel–Haenszel (1959); Greenland & Robins (1985); Peto & Peto (1972); Gehan (1965); Breslow (1970, 1974); Tarone (1975); Berry, Kitchin & Mock (1991); Cox (1972); Efron (1977); Schoenfeld (1982); Grambsch & Therneau (1994); Harrell et al. (1982).
  - Verified against: `R 4.6.1` (`survival 3.8.6`, `coxph`) ([verification overview](../../evidence/overview.md)).

---

## Competing-risks cumulative incidence (Aalen–Johansen & Gray) {#analysis-competing-risks}

When subjects are exposed to mutually exclusive failure causes, treating competing events as ordinary right-censoring in a Kaplan–Meier curve systematically overestimates the cumulative failure probability. Competing-risks analysis estimates the nonparametric **Aalen–Johansen cumulative incidence function (CIF)** for the primary event of interest and for competing events simultaneously, computes Greenwood/Marubini–Valsecchi standard errors and confidence intervals, and compares primary-event CIF curves across two or more groups using **Gray's (1988) $K$-sample weighted subdistribution test**. It works with Survival tables (using numeric status codes such as `0` = censored, `1` = primary event, `2` = competing event) and Multiple Variables tables (see [Analysis Registry: `competing-risks`](../registry/tables.html#analysis-kind-competing-risks)).

- **Commands and aliases:** Run [`analysis.run`](../../commands.md) or `stats.run` with `competing_risks` (the preferred name), `competing_risk`, `cif`, `aalen_johansen`, `gray_test`, or `stats.competing_risks`.
- **Options and defaults:**
  - `time_column`, `status_column`, `group_column`: optional zero-based column indices when analyzing a Multiple Variables table (inferred automatically when omitted).
  - `censored_code`: numeric status code denoting right-censored subjects (default `0.0`).
  - `primary_event_code`: numeric status code denoting the primary event of interest (default `1.0`).
  - `competing_event_code`: optional specific status code for competing events; when omitted, every finite status value other than `censored_code` and `primary_event_code` is treated as a competing event.
  - `gray_rho`: weight exponent $\rho$ for Gray's test, any finite number (default `0.0`, equal weighting across time). Positive values such as $\rho = 1$ emphasize early differences; negative values such as $\rho = -1$ emphasize later ones (Gray 1988).
  - `log_log_ci`: boolean (default `true`). When `true`, computes complementary log-log transformed confidence intervals guaranteed to stay inside $[0, 1]$ (Choudhury 2002); when `false`, reports symmetric linear Wald intervals clipped to $[0, 1]$.
- **Reported outputs:**
  - **Competing-Risks Summary** (`cr-summary`): per-cohort $N$, primary events, competing events, censored counts, final primary CIF and its confidence interval, and final competing CIF and its confidence interval.
  - **Gray's K-Sample Test** (`cr-gray-test`, when $K \ge 2$ groups): weight exponent $\rho$, test statistic $\chi^2$, degrees of freedom, $P$ value, and interpretation for both the primary event CIF and the competing event CIF.
  - **CIF Schedule** (`cr-cif-<index>`): time-indexed step schedule with risk set size, primary/competing/censored counts, overall event-free survival $S(t)$ (satisfying $S(t) + I_1(t) + I_2(t) = 1$ at every event time), primary and competing CIFs, Marubini–Valsecchi/Greenwood SEs, and confidence intervals, plus step-curve overlays for plotting.
- **Diagnostic checks:** Non-negative survival times are validated; incomplete or excluded rows are summarized in the checklist. When no competing events occur, Gray's test with $\rho = 0$ reduces algebraically to the Mantel–Cox log-rank test.
- **Edge cases and limits:** Negative or non-finite follow-up times and a non-finite `gray_rho` are rejected cleanly. Cohorts with zero primary events yield a flat zero CIF with zero SE.
- **References and verification:**
  - References: Aalen & Johansen (1978); Gray (1988); Marubini & Valsecchi (1995); Fine & Gray (1999); Choudhury (2002).
  - Verified against: `R 4.6.1` `survival::survfit` multi-state Aalen–Johansen CIF and standard-error reference oracles ([verification overview](../../evidence/overview.md)).
  - Gray's test: with no competing events it matches the `survival::survdiff` log-rank and Peto–Peto statistics. Its false-positive rate is checked against Gray's (1988) published simulation (Table 1) by rerunning the same design for 2, 3, and 5 groups with no, 25%, or 50% censoring, at $\rho = 1$, $0$, and $-1$. No published data set prints individual records together with a Gray's test result, so statistic values with competing events are checked only against a separate implementation written for the test suite.
