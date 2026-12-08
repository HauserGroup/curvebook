# Interpreting P values, confidence intervals, and S-values

<!-- Audience: Tier 2 Technical Reference (explanation) — plain-language statistical guide to interpreting effect sizes, confidence/compatibility intervals, exact P values, and S-values; keep internal crate names out of this page. -->

CurveBook reports **effect sizes, confidence intervals, and exact *P* values** by default rather than splitting results into "significant" (`*`) and "not significant" (`ns`) at $P = 0.05$. This page explains why, how to read the numbers CurveBook displays, and how to use the **S-value** shown when you hover over a *P* value in a results table.

---

## Why CurveBook avoids a default `P < 0.05` cutoff {#why-no-default-dichotomy}

Treating $P = 0.049$ and $P = 0.051$ as opposite conclusions exaggerates tiny numerical differences and hides what actually matters scientifically: **how large the effect is** and **how precisely it was measured**.

- A small *P* value does not tell you whether an effect is biologically or clinically important. With enough replicates, a trivial difference can produce $P < 0.001$.
- A large *P* value does not prove there is "no effect" or that two groups are equivalent. A noisy or small experiment can easily produce $P = 0.35$ even when a substantial effect is present.
- Dichotomizing results at `0.05` encourages selective reporting and leads researchers to mistake a lack of evidence for evidence of absence (Wasserstein & Lazar, 2016; Amrhein, Greenland, & McShane, 2019).
- Comparing two groups or studies by checking whether one is "significant" and the other is "not significant" is a statistical error (Gelman & Stern, 2006; see [Comparing two results directly](#comparing-two-results)).

If a journal, lab template, or collaborator requires significance stars (`*`–`****` / `ns`), you can enable them per analysis in **Edit Analysis Parameters** (**Show significance stars (* / ns)**) and switch pairwise graph brackets from exact *P*/*q* values to **Stars** in the Graph Inspector.

---

## Start with the effect size and confidence interval {#effect-size-and-ci}

Read every comparison in two steps before looking at a *P* value:

1. **Point estimate (magnitude and direction):** What is the estimated difference, ratio, slope, EC50, or hazard ratio in the units of your assay?
2. **Confidence (compatibility) interval (precision):** Look at both ends of the interval, not just whether it crosses zero or one.

A 95% confidence interval is best read as a **compatibility interval** (Amrhein et al., 2019; Rafi & Greenland, 2020): given your data and the statistical model's assumptions (randomization, independence, distributional form, no unmeasured bias), parameter values inside the interval are the ones most compatible with your observations, while values outside it are increasingly incompatible.

| What the interval looks like | How to read it |
|---|---|
| Narrow interval far from the null (e.g., `+4.2` to `+5.1`) | High precision; the data point consistently toward a sizeable effect. |
| Narrow interval near the null (e.g., `-0.08` to `+0.11`) | High precision; any true effect is likely very small. |
| Wide interval crossing the null (e.g., `-3.5` to `+8.2`) | Low precision (inconclusive) — both a large positive effect and a moderate negative effect remain compatible with the data. |
| Unbounded / `Not bounded` (in nonlinear regression) | The data do not constrain that parameter on one or both sides (for example, a dose–response curve without an upper or lower plateau). |

> **Need to show two treatments are practically equivalent?** Do not rely on a large *P* value from a standard difference test. Run **Two One-Sided Tests (TOST)** equivalence testing in CurveBook with pre-specified equivalence margins in your assay's units.

---

## Comparing two results directly {#comparing-two-results}

A subtle and common mistake is concluding that two treatments, subgroups, or experiments disagree because one crosses a significance threshold and the other does not — **the difference between "significant" and "not significant" is not itself statistically significant** (Gelman & Stern, 2006):

- **Opposite significance, small difference:** Two independent experiments yielding $25 \pm 10$ ($P \approx 0.01$) and $10 \pm 10$ ($P \approx 0.32$) look contradictory by star count, yet their difference is $15 \pm 14$ ($P \approx 0.28$, $\text{SE} = \sqrt{10^2 + 10^2}$).
- **Matching significance, different effects:** A much larger third study yielding $2.5 \pm 1.0$ reaches the exact same *P* value as $25 \pm 10$, even though its effect size is ten times smaller and much closer to the "non-significant" $10 \pm 10$ study.
- **Test the difference or interaction directly:** To claim that Treatment A works better than Treatment B, or that an effect differs across subgroups, estimate the **difference** (or **interaction term** in two-way ANOVA / regression) and its confidence interval directly. Plotting estimates with their error bars or confidence intervals — rather than shading or starring only "significant" bars — avoids creating illusory jumps across conditions, and even with confidence intervals, avoid reducing them to a binary check of whether each interval crosses zero.

---

## Reading exact *P* values and S-values {#p-values-and-s-values}

A *P* value is the probability of observing a test statistic at least as extreme as yours **if the null hypothesis and every assumption of the statistical model were true**. It is **not** the probability that the null hypothesis is true, and $1 - P$ is **not** the probability that your hypothesis is true (Wasserstein & Lazar, 2016).

Because probabilities near zero are hard to judge intuitively, hovering over any *P*-value cell in a CurveBook results table displays its **S-value** (Shannon information / *surprisal* in bits; Rafi & Greenland, 2020):

$$S = -\log_2(P)$$

An S-value converts a *P* value into an intuitive coin-flip scale: an S-value of $S$ bits represents roughly the same amount of refutational information against the test model as seeing **$S$ heads in a row** when tossing a fair coin.

| Exact *P* value | S-value | Coin-flip intuition (fair coin) |
|---|---|---|
| `0.50` | `1.0 bits` | 1 head in a row (no surprise) |
| `0.10` | `3.3 bits` | ~3 heads in a row |
| `0.051` | `4.3 bits` | ~4 heads in a row |
| `0.049` | `4.4 bits` | ~4 heads in a row |
| `0.01` | `6.6 bits` | ~7 heads in a row |
| `0.001` | `10.0 bits` | 10 heads in a row |
| `0.0001` | `13.3 bits` | ~13 heads in a row |

Notice two things S-values make immediately obvious:

- **No cliff at `0.05`:** $P = 0.049$ (`4.4 bits`) and $P = 0.051$ (`4.3 bits`) carry virtually identical evidence against the null model.
- **Modest evidence at `0.05`:** $P = 0.05$ is only `4.3 bits` — barely more surprising than flipping four heads in a row — which helps explain why single studies near `P = 0.05` frequently fail to replicate without supporting evidence.

---

## Raw *P*, adjusted *P*, and FDR *q* values {#multiplicity-p-and-q}

When you run multiple comparisons (such as post-hoc ANOVA pairs or row-wise screening tests), CurveBook distinguishes three quantities:

- **Unadjusted (raw) *P*:** Evaluates a single comparison in isolation.
- **Family-wise adjusted *P* (Tukey, Dunnett, Holm–Šídák, Bonferroni, etc.):** Adjusted so the probability of *at least one* false positive across the entire comparison family is controlled.
- **False discovery rate *q* value (Benjamini–Hochberg, Benjamini–Yekutieli, two-stage BKY):** Estimates the expected proportion of false discoveries among all features with a *q* value at or below the reported value. Because a *q* value is an estimated false discovery rate rather than a tail probability under a single null model, CurveBook does **not** display an S-value for *q*-value cells.

For details on formatting *P* values, choosing confidence levels, and enabling opt-in significance stars, see [Number and P-value formatting](concepts.md#number-and-pvalue-formatting) and the [Statistical analyses reference](analyses.md).

---

## Further reading {#references}

1. **Gelman, A., & Stern, H. (2006).** The Difference Between "Significant" and "Not Significant" is not Itself Statistically Significant. *The American Statistician*, 60(4), 328–331. [https://doi.org/10.1198/000313006X152649](https://doi.org/10.1198/000313006X152649)
2. **Wasserstein, R. L., & Lazar, N. A. (2016).** The ASA Statement on *p*-Values: Context, Process, and Purpose. *The American Statistician*, 70(2), 129–133. [https://doi.org/10.1080/00031305.2016.1154108](https://doi.org/10.1080/00031305.2016.1154108)
3. **Amrhein, V., Greenland, S., & McShane, B. (2019).** Scientists rise up against statistical significance. *Nature*, 567(7748), 305–307. [https://doi.org/10.1038/d41586-019-00857-9](https://doi.org/10.1038/d41586-019-00857-9)
4. **Rafi, Z., & Greenland, S. (2020).** Semantic and cognitive tools to aid statistical science: replace confidence and significance by compatibility and surprise. *BMC Medical Research Methodology*, 20, 244. [https://doi.org/10.1186/s12874-020-01105-9](https://doi.org/10.1186/s12874-020-01105-9)
