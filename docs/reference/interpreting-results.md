# Interpreting P values, confidence intervals, and S-values

<!-- Audience: Tier 1 Scientist Guide (explanation) — plain-language statistical guide to interpreting effect sizes, confidence/compatibility intervals, numeric P values, and S-values; put exhaustive per-test formulas in analyses.md. -->

CurveBook leads results with **effect sizes, confidence intervals, and numeric *P* values** by default rather than splitting results into "significant" (`*`) and "not significant" (`ns`) at $P = 0.05$. This page explains why, how to read the numbers CurveBook displays, and how to use the **S-value** shown when you hover over a *P* value in a results table.

---

## Why CurveBook avoids a default *P* < 0.05 cutoff {#why-no-default-dichotomy}

Treating $P = 0.049$ and $P = 0.051$ as opposite conclusions exaggerates tiny numerical differences. It also hides what matters most scientifically: **how large the effect is** and **how precisely it was measured**.

- A small *P* value does not tell you whether an effect is biologically or clinically important. With enough replicates, even a trivial difference can produce $P < 0.001$.
- A large *P* value does not prove there is "no effect" or that two groups are equivalent. A noisy or small experiment can easily produce $P = 0.35$ even when a real effect exists.
- Dichotomizing results at 0.05 encourages selective reporting. It also leads researchers to mistake a lack of evidence for evidence of absence (Wasserstein & Lazar, 2016; Amrhein, Greenland, & McShane, 2019).
- Checking whether one group is "significant" while another is "not significant" is a statistical error (Gelman & Stern, 2006; see [Comparing two results directly](#comparing-two-results)).

If a journal, lab template, or collaborator requires significance stars (`*`–`****` / `ns`), you can enable them per analysis in **Analyze › Change Analysis Parameters…** (under **Show significance stars (* / ns)**). You can also switch pairwise graph brackets from numeric *P*/*q* values to **Stars** in the Graph Inspector.

---

## Start with the effect size and confidence interval {#effect-size-and-ci}

Read every comparison in two steps before looking at a *P* value:

1. **Point estimate (magnitude and direction):** Check the estimated difference, ratio, slope, $\text{EC}_{50}$, or hazard ratio in the units of your assay. Two-group result tables lead with these estimates first.
2. **Confidence (compatibility) interval (precision):** Look at both ends of the interval, not just whether it crosses zero or one.

A 95% confidence interval is best read as a **compatibility interval** (Amrhein et al., 2019; Rafi & Greenland, 2020). Given your data and the model's assumptions (randomization, independence, distributional form, and no unmeasured bias), values inside the interval are the ones most compatible with your observations. Values outside the interval are increasingly incompatible.

| What the interval looks like | How to read it |
|---|---|
| Narrow interval far from the null (e.g., +4.2 to +5.1) | High precision; the data point consistently toward a sizeable effect. |
| Narrow interval near the null (e.g., −0.08 to +0.11) | High precision; any true effect is likely very small. |
| Wide interval crossing the null (e.g., −3.5 to +8.2) | Low precision (inconclusive) — both a large positive effect and a moderate negative effect remain compatible with the data. |
| Unbounded (**Not bounded**, in nonlinear regression) | The data do not constrain that parameter on one or both sides (for example, a dose–response curve without an upper or lower plateau). |

> **Need to show two treatments are practically equivalent?** Do not rely on a large *P* value from a standard difference test. Run **Two One-Sided Tests (TOST)** equivalence testing in CurveBook with pre-specified equivalence margins in your assay's units.

---

## Comparing two results directly {#comparing-two-results}

A common mistake is concluding that two treatments, subgroups, or experiments disagree because one crosses a significance cutoff and the other does not. **The difference between "significant" and "not significant" is not itself statistically significant** (Gelman & Stern, 2006):

- **Opposite significance, small difference:** Two independent experiments yield estimates of $25$ ($\text{SE} = 10$, $P \approx 0.01$) and $10$ ($\text{SE} = 10$, $P \approx 0.32$). They look contradictory by star count, yet their difference is $15$ ($\text{SE} = 14 = \sqrt{10^2 + 10^2}$, $P \approx 0.28$).
- **Matching significance, different effects:** A larger third study yields $2.5$ ($\text{SE} = 1.0$) and reaches the same *P* value as $25$ ($\text{SE} = 10$). Its effect size is ten times smaller and closer to the "non-significant" $10$ ($\text{SE} = 10$) study.
- **Test the difference or interaction directly:** To claim that Treatment A outperforms Treatment B, or that an effect differs across subgroups, estimate the **difference** or **interaction term** directly with its confidence interval. Plot estimates with their intervals instead of starring only "significant" bars. Avoid reducing confidence intervals to a binary check of whether each interval crosses zero.

When simple-effect comparisons in two-way ANOVA cross $\alpha$ in one slice but not another while the interaction *P* value is large, CurveBook adds a factual note pointing to the interaction test. Similarly, non-rejecting ANOVA assumption checks stay quietly in the **Interpret Result** pane, while warnings (such as zero-variance groups or contingency percentages summing to 100) stay prominent.

---

## Reading numeric *P* values and S-values {#p-values-and-s-values}

A *P* value is the probability of observing a test statistic at least as extreme as yours **if the null hypothesis and every model assumption hold**. It is **not** the probability that the null hypothesis is true. Likewise, $1 - P$ is **not** the probability that your hypothesis is true (Wasserstein & Lazar, 2016).

Probabilities near zero are hard to judge intuitively. Hovering over any *P*-value cell in a CurveBook results table displays its **S-value** (Shannon information, or *surprisal*, in bits; Rafi & Greenland, 2020):

$$S = -\log_2(P)$$

An S-value converts a *P* value into a coin-flip scale. An S-value of $S$ bits carries roughly the same refutational information against the test model as seeing **$S$ heads in a row** on a fair coin.

| Numeric *P* value | S-value | Coin-flip intuition (fair coin) |
|---|---|---|
| 0.50 | 1.0 bits | 1 head in a row (no surprise) |
| 0.10 | 3.3 bits | ~3 heads in a row |
| 0.051 | 4.3 bits | ~4 heads in a row |
| 0.049 | 4.4 bits | ~4 heads in a row |
| 0.01 | 6.6 bits | ~7 heads in a row |
| 0.001 | 10.0 bits | 10 heads in a row |
| 0.0001 | 13.3 bits | ~13 heads in a row |

Notice two things S-values make immediately obvious:

- **No cliff at 0.05:** $P = 0.049$ (4.4 bits) and $P = 0.051$ (4.3 bits) carry almost identical evidence against the null model.
- **Modest evidence at 0.05:** $P = 0.05$ is only 4.3 bits—barely more surprising than four heads in a row. Single studies near $P = 0.05$ therefore fail to replicate often without supporting evidence.

---

## Raw *P*, adjusted *P*, and FDR *q* values {#multiplicity-p-and-q}

When you run multiple comparisons (such as post-hoc ANOVA pairs or row-wise screening tests), CurveBook distinguishes three quantities:

- **Unadjusted (raw) *P*:** Evaluates a single comparison in isolation.
- **Family-wise adjusted *P* (Tukey, Dunnett, Holm–Bonferroni, Holm–Šídák, Bonferroni, etc.):** Controls the chance of *at least one* false positive across the entire comparison family.
- **False discovery rate *q* value (Benjamini–Hochberg, Benjamini–Yekutieli, two-stage BKY):** Estimates the expected share of false discoveries among features at or below that *q* value. Because a *q* value is an estimated false discovery rate rather than a single-test tail probability, CurveBook omits S-values on *q*-value cells.

For details on formatting *P* values, choosing confidence levels, and enabling opt-in significance stars, see [Number and P-value formatting](concepts.md#number-and-pvalue-formatting) and the [Statistical analyses reference](analyses.md).

---

## Further reading {#references}

1. **Gelman, A., & Stern, H. (2006).** The Difference Between "Significant" and "Not Significant" is not Itself Statistically Significant. *The American Statistician*, 60(4), 328–331. [https://doi.org/10.1198/000313006X152649](https://doi.org/10.1198/000313006X152649)
2. **Wasserstein, R. L., & Lazar, N. A. (2016).** The ASA Statement on *p*-Values: Context, Process, and Purpose. *The American Statistician*, 70(2), 129–133. [https://doi.org/10.1080/00031305.2016.1154108](https://doi.org/10.1080/00031305.2016.1154108)
3. **Amrhein, V., Greenland, S., & McShane, B. (2019).** Scientists rise up against statistical significance. *Nature*, 567(7748), 305–307. [https://doi.org/10.1038/d41586-019-00857-9](https://doi.org/10.1038/d41586-019-00857-9)
4. **Rafi, Z., & Greenland, S. (2020).** Semantic and cognitive tools to aid statistical science: replace confidence and significance by compatibility and surprise. *BMC Medical Research Methodology*, 20, 244. [https://doi.org/10.1186/s12874-020-01105-9](https://doi.org/10.1186/s12874-020-01105-9)
