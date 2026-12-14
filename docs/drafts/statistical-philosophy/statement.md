# ⚠️ DRAFT — CurveBook Statistical Philosophy Statement ⚠️

> [!WARNING]
> **THIS IS A DRAFT. IT IS NOT POLICY, NOT PUBLISHED, AND NOT A DESCRIPTION OF WHAT CURVEBOOK DOES TODAY.**
>
> - **Do not cite, link to, or follow anything here.** Agents and contributors: treat this file as a maintainer's working draft only.
> - **Several claims below are not yet true of the shipped app.** See [Where we fall short](#where-we-fall-short).
> - The `SP`/`SPD` IDs point to the [internal statistical specification](../../statistical-philosophy.md).
> - Remove the IDs, crate names, and this banner before any version is published (Tier 1 pages carry none of them).

---

## Learning from small, noisy experiments, honestly

A software default can change which observations count, how large an effect looks and how much uncertainty you see.

CurveBook has opinions about those choices. We explain them so you can judge whether they fit your experiment.

### 1. Show the data.

A bar with an SEM whisker can hide three points, a skewed cloud, or a single wild mouse, and nobody can tell which. So CurveBook draws the observations and puts the summary on top of them. If a group has three measurements, you see three points. Three points don't need dressing up as an error bar.

→ `SP2.1`, `SP2.2`

### 2. Lead with the effect, not the asterisk.

How big was the change? How precisely did you measure it? CurveBook leads with the estimate and its interval, followed by the numeric *P* value. If you know what size of change would matter, compare that with both ends of the interval.

→ `SP1`

### 3. Start with your question and your design.

The same paired measurements can tell you how much a response changed or how many times larger it became. Both analyses keep the pairs together. CurveBook never switches tests based on a normality check.

→ `SP3.1`, `SP3.2`, `SP3.4`

### 4. Six wells are not six experiments.

Six wells from one treated dish help you measure that dish more precisely. For a treatment assigned to the dish, they still represent one experimental unit. CurveBook shows what counted towards *n* and where it assumed independence.

→ `SP3.4`, `SP3.6`, `SP3.7`

### 5. We build for the bench.

With four animals per group, one animal can change the estimate substantially. A normality check has little power to detect problems. When only the most extreme results reach significance, those estimates can exaggerate the effect.

→ `SP7`

### 6. A fitted curve is a model, not a decoration.

A curve can fit the observations closely while leaving potency uncertain. If the experiment never reaches a plateau, CurveBook flags poorly determined estimates. It explains when an interval would be unreliable.

→ `SP6` (`SP6.5`, `SP6.6` still provisional)

### 7. You decide what to exclude.

Outlier tools flag points for you to investigate. CurveBook records your choices and, where possible, shows how much the estimate changes when you include all the observations. It flags results that depend on a cutoff chosen from the same data.

→ `SP5`, `SP3.2`

### 8. We explain our defaults.

For independent group means, CurveBook defaults to comparisons that allow unequal variances. It controls the risk of false positives across follow-up comparisons you interpret together. You can see why each default applies and what the alternatives assume.

→ `SP4`, `SP8.4`

### 9. Every result is a record.

A CurveBook result records what ran and how it was produced. It names the method and settings used, records any exclusions, transformations, or approximations, and states the assumptions that matter for interpreting the result.

→ `SP8`, `SP4.3`

### 10. Explain once, then get out of the way.

Routine caveats stay in the details. If CurveBook cannot calculate a valid test or interval, it explains what is missing. You decide what the evidence means for your experiment.

→ `SP10`

---

## Things we won't build

- Automatic test switching based on a normality or variance check of the same data.
- A "Pass" badge for an assumption a test merely failed to reject.
- Silent outlier removal, or a one-click "clean my data" button.
- "Small / medium / large" labels on effect sizes, whatever the biology.
- Power calculated after the fact from a study's observed effect.
- Result views that hide the non-significant comparisons.
- Pre-filled equivalence bounds, or a search for the cutpoint with the smallest *P*.

→ `SP3.2`, `SP3.5`, `SP5`, `SP7.3`, `SP8`, `SP11.1`, Appendix A

---

## Where we fall short

Some of this isn't true yet. In places, CurveBook still defaults to SD bars, to equal-variance tests, and to uncorrected follow-up comparisons. We list those gaps openly and fix them one by one. Writing the principles down first is how we keep ourselves honest about the distance.

| Statement says | CurveBook today | Deviation |
|---|---|---|
| Show the data with an honest summary (1) | New group graphs default to SD bars | `SPD13` |
| Selection based on observed data is disclosed (7) | ROC analysis always reports a data-driven "optimal" cutoff | `SPD12` |
| No equal-variance assumption by default (8) | Unpaired two-group tests and one-way ANOVA default to equal-variance methods | `SPD14` |
| Error-rate control for follow-up comparisons (8) | Post-hoc comparisons default to no correction | `SPD15` |
| Assumption checks report what they found | A few assumption checks, including some nonlinear curve-fit diagnostics, still show a "Pass" badge when a test finds no problem | `SPD3` |
| No pre-filled equivalence bounds (won't build) | The two-group equivalence test pre-fills −0.5 to +0.5 | `SPD9` |

---

## Draft notes (remove before publishing)

- **This version** blends the earlier punchy statement with a plainer, first-person voice. It deliberately avoids naming statistical schools; tenet 9 describes behaviour instead.
- **Checked against the code (December 2026):** no effect-size magnitude labels, no observed-power output (`achieved_power` is power at the rounded-up planned *n*; see `SPD8`), and no minimum-*P* cutpoint search exist, so those lines hold today.
- **Tenet 6** covers parameter uncertainty (`SP6.3`). Keep the provisional fit recommendations out of public guidance until verified.
- **Open:** whether the published version keeps the "Where we fall short" table (recommended) or only the paragraph above it.
