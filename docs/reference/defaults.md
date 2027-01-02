# Why CurveBook chooses these defaults

<!-- Audience: Tier 1 Scientist Guide (explanation) — plain-language guide to CurveBook's deliberate statistical, graphing, and interface defaults with reviewer-ready wording; put exhaustive per-option parameter keys in analyses.md and graphs.md. -->

CurveBook makes deliberate statistical and graphing choices instead of hiding behind legacy convention. Every default aims to protect small-sample experiments from common errors while keeping familiar alternatives one click away.

This guide explains why CurveBook chooses each default, when you might switch, and how to explain these choices to peer reviewers. For compiled defaults and reviewer sentences from the engine, see the [Defaults and rationales registry](registry/defaults.html). For exact parameter keys and options, see the [Statistical analyses reference](analyses.md), [Curve fitting reference](fitting.md), and [Graphs and page layouts](graphs.md).

---

## Our approach to defaults {#approach}

Defaults quietly shape which observations count, which effect is estimated, and how uncertainty is calculated. When strong statistical evidence supports one method over another, CurveBook picks the safer method as the starting point.

- **Alternatives stay beside the default.** Student's *t*, ordinary ANOVA, SD or SEM bars, and significance stars remain easy to reach and are labeled with what they assume.
- **Nothing changes behind your back.** CurveBook never runs a hidden normality or variance pretest to swap your test automatically.
- **Saved projects never shift silently.** New defaults apply only to newly created analyses and graphs. Reopening an older project preserves its stored methods, results, and palettes.

---

## Summary of key defaults {#summary}

| Area | Default | Familiar alternative | Why CurveBook starts here |
|---|---|---|---|
| Unpaired two-group and one-way means | Welch's *t* test and Welch's ANOVA | Student's *t* and ordinary ANOVA | Controls false positives when variances or group sizes differ. |
| Follow-up multiple comparisons | Family-wise error control (Games–Howell, Holm–Welch, Holm–Bonferroni) | Unadjusted *P* values or FDR *q* values | Limits the chance of any false positive in a defined family. |
| New group graphs | Individual data points, mean crossbar, and 95% CI | Bar charts with SD or SEM | Shows sample size, spread, clusters, and outliers directly. |
| Very small groups on new graphs | Individual points and mean mark only ($n \le 3$) | Explicit error bars of your choice | Avoids noisy, misleading intervals on three or fewer observations. |
| New forest plots of a column named after a ratio | Ratio scale, no-effect line at 1 | Scale of differences (`forest_ratio_scale: false`) | A hazard or odds ratio of 1 means no effect, so a line at 0 would mislead. |
| Default figure palette | Curvebook palette with dark outlines and light-line edges | Curvebook bright, Okabe–Ito, Paul Tol, Monochrome | Keeps every series legible on white paper, in print, and with CVD. |
| *P* values and significance markers | Exact numeric *P* values with hover S-values; stars off | Significance stars and brackets | Preserves full evidential precision without a binary 0.05 cliff. |
| Repeated-measures ANOVA | Greenhouse–Geisser sphericity correction | Huynh–Feldt, uncorrected *F*, or REML mixed model | Protects against violated sphericity without a Mauchly pretest. |
| Mixed-effects and nested models | REML with Kenward–Roger degrees of freedom | Satterthwaite degrees of freedom | Reduces variance bias and protects small-sample *P* values. |
| Nonlinear curve-fit intervals | Profile-likelihood confidence intervals | Symmetric Wald intervals | Captures asymmetric parameter uncertainty and open plateaus. |
| Descriptive statistics | Five core summary groups; normality battery off | Full metrics under **More statistics**; standalone normality | Keeps routine tables focused and avoids automatic normality gates. |
| Multi-column one-sample and 3+ cohort survival | Holm–Bonferroni multiplicity adjustment | Unadjusted *P* values or FDR | Controls family-wise error across multiple columns or cohorts. |
| Two-way and factorial ANOVA post-hoc | Off by default; Holm–Bonferroni when you opt in | Tukey HSD, Dunnett, Holm–Šídák, or unadjusted | Lets the scientific question define the comparison family first. |
| Confidence level | 95% confidence (two-sided $\alpha = 0.05$) | 90%, 99%, or any study-specific level | Provides a shared precision baseline you can adjust per study. |
| Exclusions and data edits | Explicit recorded user action only | Manual exclusion or user-triggered ROUT | Keeps raw measurements intact and makes every removal auditable. |

---

## Statistical defaults {#statistical-defaults}

### Unpaired mean comparisons: Welch's tests {#welch-unpaired}

New unpaired two-group comparisons start with **Welch's *t* test**, and new independent one-way comparisons start with **Welch's ANOVA**. Pooled Student's *t* and ordinary ANOVA assume equal population variances across groups.

When variances and sample sizes differ, equal-variance tests can inflate false positives. Welch's tests keep Type I error controlled with minimal power loss even when variances happen to match. Checking variances first with a preliminary *F* or Levene test and then switching methods also distorts error rates, so CurveBook starts with Welch directly.

Welch's tests still assume approximate within-group normality. For strongly skewed small samples, trimmed means or rank tests stay one choice away; for positive fold-change data, use log-scale tests. Pooled Student's *t* and ordinary ANOVA remain beside Welch, labeled as assuming equal variances.

### Follow-up families and multiplicity control {#multiplicity}

Multi-group follow-up comparisons default to **family-wise error rate (FWER)** control across the defined comparison family, and CurveBook always reports every comparison in that family.

- **Welch one-way ANOVA** defaults to **Games–Howell** for all pairs and **Holm-adjusted Welch tests** against a control.
- **Equal-variance and repeated-measures one-way ANOVA** default to **Tukey–Kramer** for all pairs and **Dunnett** against a control.
- **Multi-column one-sample tests** (one-sample *t*, one-sample ratio *t*, and one-sample Wilcoxon) default to **Holm–Bonferroni** when you test two or more columns together.
- **Kaplan–Meier survival** defaults to **Holm–Bonferroni** pairwise adjustments when comparing three or more cohorts, while two-cohort comparisons remain unadjusted.
- **Two-way and multifactor ANOVA** run no post-hoc tests by default because the relevant family depends on your question. When you opt in to post-hoc comparisons on a target factor, CurveBook starts with **Holm–Bonferroni** across that factor, with **Tukey HSD**, **Dunnett**, and **Holm–Šídák** right beside it.
- **Multiple row-wise tests and *P*-value stacks** keep **Benjamini–Hochberg FDR** ($Q = 0.05$) because screening panels evaluate many endpoints together.

Unadjusted *P* values and FDR *q* values stay one choice away whenever your design calls for them.

### Repeated-measures ANOVA: Greenhouse–Geisser correction {#greenhouse-geisser}

Classical repeated-measures ANOVA assumes sphericity, meaning pairwise differences between conditions have equal variance. Violations of sphericity make uncorrected *F* tests too liberal.

New repeated-measures one-way and factorial ANOVA analyses therefore apply the **Greenhouse–Geisser** degrees-of-freedom adjustment by default rather than gating on a preliminary Mauchly test. With two within-subject levels, sphericity holds automatically ($\hat{\varepsilon} = 1$). Huynh–Feldt, uncorrected *F* tests, and REML mixed-effects models remain one choice away.

### Mixed-effects and nested models: REML and Kenward–Roger {#reml-kenward-roger}

Nested *t* tests, nested one-way ANOVA, and mixed-effects repeated-measures models use **restricted maximum likelihood (REML)** with **Kenward–Roger** denominator degrees of freedom.

In typical lab sample sizes, ordinary maximum likelihood underestimates random-effect variance. REML reduces that small-sample bias, and Kenward–Roger adjusts fixed-effect tests for the extra uncertainty in estimated variance components. Satterthwaite degrees of freedom stay available as an alternative.

### Nonlinear curve fits: profile-likelihood intervals {#profile-likelihood}

Parameters in nonlinear models—such as $\text{EC}_{50}$, $\text{IC}_{50}$, or rate constants—often have asymmetric uncertainty. Symmetric Wald intervals assume a quadratic error surface and can miss that asymmetry or cross physical boundaries.

CurveBook therefore computes **profile-likelihood confidence intervals** by default for nonlinear least-squares fits. When the data do not constrain a parameter on one side, or when a fit reaches an active bound, CurveBook reports an open or one-sided interval rather than inventing a narrow symmetric bound. Symmetric Wald intervals remain available in the fit **Output** settings.

### Focused Descriptive Statistics without a normality gate {#descriptive-defaults}

New **Descriptive Statistics** analyses show five everyday summary groups by default: Min/Max/Range, Quartiles/Median/IQR, Mean/SD/SEM, CI of Mean, and %CV (alongside sample size and excluded counts). Specialist metrics—such as geometric, harmonic, and trimmed means, skewness, kurtosis, robust spread, and bootstrap median CIs—sit cleanly under **More statistics**.

CurveBook also leaves the normality test battery off by default in routine descriptive tables. Running normality tests automatically encourages pretest switching, and formal tests have very low power in small lab groups ($n < 8$). When you want to inspect distributional shape directly, run the standalone normality analysis, which leads with Normal Q–Q coordinates and Shapiro–Wilk *W*.

### Numeric *P* values, S-values, and 95% confidence {#p-values-and-confidence}

CurveBook leads results with the estimated effect and its confidence interval, followed by an exact numeric *P* value. Hovering over a *P* value displays its **S-value** ($S = -\log_2 P$), translating refutational evidence into an intuitive coin-flip scale. Significance stars are off by default so results are not reduced to a 0.05 cliff, and can be enabled per analysis when a journal requires them. See [Interpreting P values, confidence intervals, and S-values](interpreting-results.md) for a full guide.

Two-sided **95% confidence intervals** ($\alpha = 0.05$) serve as a familiar starting baseline for comparing precision across studies. It is a convention rather than a scientific law, and you can switch to 90%, 99%, or a study-specific level on any analysis.

---

## Graphing and interface defaults {#graphing-defaults}

### Individual points, 95% CI, and small-*n* clarity {#points-and-small-n}

New Column, Grouped, and Nested graphs plot **every individual observation** (or one mean per biological unit on Nested tables) with a **mean crossbar and 95% confidence interval**, rather than bar-only charts. Bar charts hide sample size, skew, bimodal clusters, and outliers.

When a group has $n \le 3$ active observations, new group graphs omit the default 95% CI error bar so the figure shows individual points and the center mark cleanly without wide, noisy intervals. If you choose an error bar explicitly, CurveBook always draws it. Bar charts, box plots, violins, rainclouds, and SD or SEM error bars stay available in **Change › Change Graph Type…** and **Change › Format Graph**.

### Curvebook palette with dark outlines {#palette-default}

New graphs use the **Curvebook** palette (indigo, coral, forest, honey, sky, plum, teal, and olive), adapted from Paul Tol's muted colors for color-vision deficiency safety. Markers receive a dark ink outline, and solid lines in lighter hues receive a thin dark edge so every series stays clear on white paper and in print.

A vivid companion palette (**Curvebook bright**) fits slides and posters, and Okabe–Ito, Paul Tol, ColorBrewer, and Monochrome Print palettes remain in the palette menu. Saved graphs keep whatever palette they were created with.

### Explicit exclusions and stable saved files {#exclusions-and-stability}

CurveBook never silently drops an outlier, transforms raw data, or overwrites an observation. Every cell exclusion is an explicit user step (with an optional reason recorded for methods reports and audits), and excluded values remain visible in the table.

Likewise, updating CurveBook never shifts a saved study behind your back. Every saved analysis reopens with the exact method, correction, and settings it originally ran, and every saved graph keeps its stored representation and palette.

---

## Reviewer-ready wording {#reviewer-wording}

You can copy and adapt these short sentences for manuscript methods sections or responses to reviewers:

- **Welch's unpaired tests:** *"Unpaired groups were compared using Welch's unequal-variance test rather than a pooled-variance test so Type I error remains controlled without relying on a preliminary equal-variance pretest (Delacre et al., 2017, 2019)."*
- **Family-wise follow-up comparisons:** *"Pairwise follow-up comparisons controlled the family-wise error rate across the predefined comparison family (Games–Howell for all pairs or Holm-adjusted Welch tests versus control), and every comparison in the family is reported."*
- **Individual points with 95% CI:** *"Group figures display individual experimental-unit observations alongside group means and 95% confidence intervals rather than dynamite bars (Weissgerber et al., 2015)."*
- **Nested unit means with 95% CI:** *"Group figures display one mean per experimental unit alongside the mean of the unit means and its 95% confidence interval; technical replicates were averaged within each unit (Lazic et al., 2018)."*
- **Greenhouse–Geisser sphericity correction:** *"Repeated-measures ANOVA F tests applied the Greenhouse–Geisser degrees-of-freedom correction to guard against violations of sphericity without relying on a preliminary Mauchly test (Greenhouse & Geisser, 1959; Maxwell, Delaney, & Kelley, 2017)."*
- **REML with Kenward–Roger degrees of freedom:** *"Repeated-measures and mixed-effects models were fitted by restricted maximum likelihood (REML) with Kenward–Roger denominator degrees of freedom (Kenward & Roger, 1997)."*
- **Profile-likelihood curve-fit CIs:** *"Uncertainty for nonlinear regression parameters is reported as profile-likelihood confidence intervals to reflect parameter-space asymmetry (Venzon & Moolgavkar, 1988)."*
- **Numeric *P* values:** *"Exact numeric P values are reported alongside effect estimates and confidence intervals rather than relying solely on dichotomous significance thresholds (Wasserstein & Lazar, 2016)."*
- **95% confidence baseline:** *"Two-sided 95% confidence intervals (alpha = 0.05) were used as the baseline precision level unless a study-specific threshold was prespecified."*

---

## Where next {#where-next}

- [Defaults and rationales registry](registry/defaults.html) — compiled solver, graph, layout, analysis, and schema defaults with reviewer-ready sentences.
- [Interpreting P values, confidence intervals, and S-values](interpreting-results.md) — how to read compatibility intervals, S-values, and multi-comparison tables.
- [Statistical analyses reference](analyses.md) — per-test options, assumptions, and defaults across every analysis family.
- [Curve fitting reference](fitting.md) — nonlinear solvers, weighting, constraints, and profile-likelihood diagnostics.
- [Graphs and page layouts](graphs.md) — graph types, error bars, palettes, and publication export settings.
- [Using the desktop application](using-the-app.md) — workspace controls, **Interpret Result**, and keyboard shortcuts.
