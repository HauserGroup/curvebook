# Survival & competing-risks analyses

<!-- Audience: Tier 2 Technical Reference (reference) — complete statistical formulas, parameters, assumptions, edge cases, and citations belong here; keep desktop-gui.md and get-started.md concise for beginners. -->

Kaplan–Meier survival curves, log-rank and Gehan–Breslow–Wilcoxon tests, Cox proportional hazards, RMST, and Aalen–Johansen competing-risks cumulative incidence with Gray's test — matching the **Survival** group in **Analyze › Analyze…**. Shared settings are documented in [Statistical analyses reference](../analyses.md).

---

## Survival analysis (Kaplan–Meier and Cox PH) {#analysis-survival}

### Overview & when to use

Use this analysis to estimate time-to-event survival curves or model hazard rates with multiple covariates. Open it from **Analyze › Analyze…** under **Survival**.

- **Kaplan–Meier** estimates nonparametric survival curves and compares cohorts using the Mantel–Cox log-rank, Gehan–Breslow–Wilcoxon, or Tarone trend test ($\ge 3$ cohorts). It also computes hazard ratios, optional two-cohort median survival ratios, optional Restricted Mean Survival Time (RMST) over $[0, \tau]$, and pairwise multiplicity-adjusted comparisons. It supports **Survival** and **Multiple Variables** tables. To estimate median follow-up by reverse Kaplan–Meier, swap the event and censored status codes.
- **Cox proportional hazards regression**, $h(t \mid X) = h_0(t)\exp(X \beta)$, models multiple continuous and categorical predictors simultaneously with Efron (default), Breslow, or exact tie handling, Wald or profile-likelihood confidence intervals, optional nested likelihood-ratio model comparisons, and predicted survival curves for user-defined covariate profiles. It supports **Multiple Variables** tables.

### Reported outputs & interpretation

- **Kaplan–Meier outputs:**
  - **Summary:** Leads with per-cohort `Events / N` counts alongside median survival with Brookmeyer–Crowley confidence intervals, subject, event, and censored counts. Confidence bands use Kalbfleisch–Prentice $\ln(−\ln S(t))$ bounds (staying within $[0, 1]$) by default, or symmetric linear Greenwood bounds.
  - **Median Ratio** (optional, two cohorts): Ratio of median survival times with confidence interval.
  - **Number at Risk** and step-curve overlays for plotting.
  - **Model Comparison:** $\chi^2$, df, and *P* values for the log-rank, Gehan–Breslow–Wilcoxon, and Tarone trend tests.
  - **Parameters and CIs (Hazard Ratio):** Leads with the stratified **Mantel–Haenszel** hazard ratio and confidence interval alongside adjacent **Median survival (A)** and **Median survival (B)** with their confidence intervals, followed by **Log-rank (O/E approx.)** (Pike observed/expected approximation) and **Peto one-step (approx.)**. Unavailable estimates or intervals display an em dash (`—`) with an explanatory footnote. When the Mantel–Haenszel and Pike O/E log-rank hazard ratios diverge by more than `1.5×`, CurveBook adds a factual informational note explaining that Pike O/E attenuates toward 1 under large hazard ratios or non-proportional hazards and pointing to the adjacent median survival columns as an absolute time-scale summary (Mantel & Haenszel 1959; Pike 1972; Royston & Parmar 2013).
  - **Multiple Comparisons** ($\ge 3$ cohorts): New Kaplan–Meier analyses with three or more cohorts default to **Holm–Bonferroni** pairwise log-rank adjustment (1–2 cohort analyses stay unadjusted; explicit `None` overrides and saved projects keep their settings). Other multiplicity methods remain selectable (see [Statistical analyses reference](../analyses.md)).
  - **Restricted Mean Survival Time (RMST)** (optional): Horizon $\tau$ has no default for new analyses and must be entered by the user ($\tau > 0$); reports per-group RMST with Greenwood-type SE and Wald CI, plus pairwise RMST differences and log-scale delta-method RMST ratios with CIs and *P* values.
- **Cox PH outputs:**
  - **Parameters and CIs:** $\hat{\beta}_j$, SE, Wald $z$ and *P*, hazard ratio $\exp(\hat{\beta}_j)$ with delta-method SE and Wald or profile-likelihood CI (prefer profile-likelihood CIs for small samples), and omnibus likelihood-ratio $\chi^2$. Interpret hazard ratios alongside absolute predicted survival curves (or RMST), especially when Schoenfeld diagnostics suggest non-proportional hazards under which a single hazard ratio loses constant-ratio meaning.
  - **Covariance Matrix:** Parameter correlation matrix.
  - **Baseline Survival** and **Covariate Profile Survival:** $H_0(t)$ and $S_0(t)$ at covariate means, plus predicted survival curves for custom covariate profiles.
  - **Model Comparison** and **Log-Minus-Log:** Nested likelihood-ratio test, and a table of $\ln(−\ln \hat{S}(t))$ coordinates for the baseline curve that you can plot.
  - **Model checks:** Harrell's $C$-index and Grambsch–Therneau tests of proportional hazards, reported as Schoenfeld *P* values (the Schoenfeld residuals themselves are not listed).
  - **Residuals (automation only):** Cox–Snell, martingale, and deviance residuals when `emit_cox_snell_residuals` is on (off by default).

See [Analysis Registry: `survival`](../registry/tables.html#analysis-kind-survival) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Proportional hazards, censoring & model quality:** Both Kaplan–Meier and Cox PH rely on the uncheckable assumption of non-informative (independent) censoring—that censored subjects have the same future hazard as those remaining under follow-up. The diagnostic checklist reports the global Grambsch–Therneau Schoenfeld *P* value and Harrell's $C$-index. The Schoenfeld test cannot be estimated with fewer than 3 events. Check the **Events** value yourself, because the Cox checklist does not warn about low event counts in general.
- **Separation and collinearity:** In Cox PH, monotone likelihood (separation) or collinear predictors trigger a warning and non-converged status. Unstable Wald SEs and CIs are suppressed while the omnibus likelihood-ratio *P* value is retained.
- **Input validation:** Negative follow-up times and invalid censoring codes fail validation.
- **Open or unestimable bounds:** When either arm has no events, O/E and Mantel–Haenszel hazard ratios cannot be estimated. When $S(t)$ never falls below the required survival level, the upper Brookmeyer–Crowley median bound remains open.

### Defaults {#survival-defaults}

| Analysis | Setting | Default |
|---|---|---|
| **Kaplan–Meier** | Status codes & unrecognized values | `event_code = 1`, `censored_code = 0`, `treat_other_as = exclude` |
| **Kaplan–Meier** | Confidence bounds | Asymmetrical Kalbfleisch–Prentice $\ln(-\ln S(t))$ bounds (`asymmetrical_greenwood_ci = true`) |
| **Kaplan–Meier** | Pairwise multiplicity ($\ge 3$ cohorts) | **Holm–Bonferroni** (`holm_bonferroni`; 1–2 cohorts: `none`; threshold `0.05`) |
| **Kaplan–Meier** | Optional modules | `ratio_median_ci = false`, `compute_rmst = false` (no default $\tau$ horizon when enabled) |
| **Cox PH** | Tie handling & CIs | Efron ties (`tie_method = efron`), symmetric Wald CIs (`ci_method = wald`) |
| **Cox PH** | Status codes & diagnostics | `event_code = 1`, `censored_code = 0`, `treat_other_as = exclude`, `emit_cox_snell_residuals = false` |

### References & verification

- **References:** Kaplan & Meier (1958); Greenwood (1926); Kalbfleisch & Prentice (2002); Brookmeyer & Crowley (1982); Klein & Moeschberger (2003), Royston & Parmar (2013) & Uno et al. (2014) (RMST); Mantel (1966) & Mantel–Haenszel (1959); Pike (1972); Greenland & Robins (1985); Peto & Peto (1972); Gehan (1965); Breslow (1970, 1974); Tarone (1975); Berry, Kitchin & Mock (1991); Cox (1972); Efron (1977); Schoenfeld (1982); Grambsch & Therneau (1994); Harrell et al. (1982).
- **Verification:** Verified against R (`survival` package, including `survfit` and `coxph`) reference oracles ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `kaplan_meier` (preferred), `survival`, `log_rank`, `cox_ph`, or `cox`.
- **Kaplan–Meier options:** `log_rank_mantel_cox`, `gehan_breslow_wilcoxon`, `trend_test`, `asymmetrical_greenwood_ci`, `event_code`, `censored_code`, `treat_other_as`, `ratio_median_ci` (default `false`), `compute_rmst` (default `false`), `rmst_horizon` (required finite $\tau > 0$ when `compute_rmst` is `true`; no default for new analyses), `multiplicity`, `threshold` (default `0.05`), `report_confidence_intervals`, `control_column`, `selected_pairs`, and Multiple Variables indices `mv_time_column`, `mv_status_column`, `mv_group_column`.
- **Cox PH options:** `time_column`, `status_column`, `predictor_columns`, `reference_levels`, `formula`, `tie_method` (`efron`, `breslow`, `exact`), `ci_method` (Wald or profile-likelihood), `nested_comparison`, `covariate_profiles`, `emit_cox_snell_residuals`, `event_code`, `censored_code`, and `treat_other_as`.
- **Full wire schema:** See [Analysis Registry: `survival`](../registry/tables.html#analysis-kind-survival) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>

---

## Competing-risks cumulative incidence (Aalen–Johansen & Gray) {#analysis-competing-risks}

### Overview & when to use

When subjects face mutually exclusive failure causes, treating competing events as ordinary right-censoring in a Kaplan–Meier curve systematically overestimates the cumulative failure probability. Use this analysis to estimate the nonparametric Aalen–Johansen cumulative incidence function (CIF) for the primary and competing events simultaneously and to compare CIF curves across two or more groups with Gray's $K$-sample weighted subdistribution test. Open it from **Analyze › Analyze…** under **Survival**.

It works with **Survival** tables (using numeric status codes such as `0` = censored, `1` = primary event, `2` = competing event) and **Multiple Variables** tables. Gray's weight exponent $\rho$ defaults to `0` (equal weighting across time); positive values (such as $\rho = 1$) emphasize early differences, and negative values (such as $\rho = −1$) emphasize later differences.

### Reported outputs & interpretation

- **Competing-Risks Summary:** Per-cohort $N$, primary event, competing event, and censored counts, plus final primary and competing CIF estimates with confidence intervals.
- **Gray's K-Sample Test** ($K \ge 2$ groups): Weight exponent $\rho$, test statistic $\chi^2$, degrees of freedom, *P* value, and interpretation for both the primary event CIF and the competing event CIF.
- **CIF Schedule:** Time-indexed step schedule with risk set size, primary/competing/censored counts, overall event-free survival $S(t)$ (satisfying $S(t) + I_1(t) + I_2(t) = 1$ at every event time), primary and competing CIFs, Marubini–Valsecchi/Greenwood SEs, confidence intervals (complementary log-log bounds guaranteed inside $[0, 1]$ by default, or clipped symmetric Wald bounds), and step-curve overlays.

See [Analysis Registry: `competing-risks`](../registry/tables.html#analysis-kind-competing-risks) for the complete table and scalar catalog.

### Assumptions, diagnostics & edge cases

- **Equivalence without competing events:** When no competing events occur, Gray's test with $\rho = 0$ reduces algebraically to the Mantel–Cox log-rank test.
- **Zero primary events:** Cohorts with no primary events yield a flat zero CIF with zero SE.
- **Input validation:** Negative or non-finite follow-up times and non-finite $\rho$ values are rejected cleanly. Incomplete or excluded rows are summarized in the diagnostic checklist.

### Defaults {#competing-risks-defaults}

| Setting | Default |
|---|---|
| Status codes | `censored_code = 0.0`, `primary_event_code = 1.0`, `competing_event_code` unset (any other finite code treated as competing) |
| Gray's weight exponent ($\rho$) | `0.0` (unweighted across time) |
| Confidence intervals | Complementary log-log bounds guaranteed inside $[0, 1]$ (`log_log_ci = true`) |

### References & verification

- **References:** Aalen & Johansen (1978); Gray (1988); Marubini & Valsecchi (1995); Fine & Gray (1999); Choudhury (2002).
- **Verification:** Aalen–Johansen CIF and standard-error estimates are verified against R (`survival::survfit` multi-state oracles). With no competing events, Gray's test matches R (`survival::survdiff`) log-rank and Peto–Peto statistics. Its false-positive rate is verified against Gray's (1988, Table 1) simulation design across 2, 3, and 5 groups with 0%, 25%, and 50% censoring at $\rho = 1, 0, −1$. Because no published dataset prints individual records alongside a Gray's test statistic with competing events, those statistic values are checked against an independent reference implementation ([verification overview](../../evidence/overview.md)).

<details>
<summary>Automation (CLI & JSON options)</summary>

- **Commands:** Run [`analysis.run`](../../commands.md) or `stats.run` with `kind` set to `competing_risks` (preferred), `competing_risk`, `cif`, `aalen_johansen`, `gray_test`, or `stats.competing_risks`.
- **Key options:** `time_column`, `status_column`, `group_column` (optional 0-based Multiple Variables indices), `censored_code` (default `0.0`), `primary_event_code` (default `1.0`), `competing_event_code` (optional; when omitted, any finite code other than censored or primary is treated as competing), `gray_rho` (default `0.0`), and `log_log_ci` (boolean, default `true`).
- **Full wire schema:** See [Analysis Registry: `competing-risks`](../registry/tables.html#analysis-kind-competing-risks) and [Control protocol & batch runs](../automation/control-and-batch.md).

</details>
