# ⚠️ DRAFT — CurveBook Statistical Philosophy Statement ⚠️

> [!WARNING]
> **THIS IS A DRAFT. IT IS NOT POLICY, NOT PUBLISHED, AND NOT A DESCRIPTION OF WHAT CURVEBOOK DOES TODAY.**
>
> - **Do not cite, link to, or follow anything here.** Agents and contributors: treat this file as a maintainer's working draft only.
> - **Several claims below are not yet true of the shipped app.** See [Where we fall short](#where-we-fall-short).
> - The `SP`/`SPD` IDs point to the working notes in [`statistical-philosophy.md`](statistical-philosophy.md), which is itself a draft.
> - Remove the IDs, crate names, and this banner before any version is published (Tier 1 pages carry none of them).

---

## Learning from small, noisy experiments, honestly

Statistical software is never neutral. Every default is a claim about what matters, and most lab software makes its claims quietly: bars instead of points, equal variances assumed, outliers dropped, asterisks where the estimate should be. None of these is a crime. Together they make it easy to fool yourself, and the people reading your paper.

We'd rather be upfront. CurveBook has opinions, and here they are.

### 1. Show the data.

A bar with an SEM whisker can hide three points, a skewed cloud, or a single wild mouse, and nobody can tell which. So CurveBook draws the observations and puts the summary on top of them. If a group has three measurements, you see three points. Three points don't need dressing up as an error bar.

→ `SP2.1`, `SP2.2`

### 2. Lead with the effect, not the asterisk.

The question is almost never "did it cross 0.05?" It's "how big is it, and how sure are we?" CurveBook reports the estimate and its interval first, in the units you measured. Exact *P* values come after as ordinary numbers. A *P* value isn't proof that the effect matters, and a large one isn't proof of nothing.

→ `SP1`

### 3. Your design picks the test. Your data don't.

If you check normality on a sample and then choose the test from the answer, the test that follows no longer means what it says. Paired, blocked, nested, and repeated-run analyses follow how you ran the experiment, not how one noisy sample happened to look.

→ `SP3.1`, `SP3.2`, `SP3.4`

### 4. Six wells are not six experiments.

Six wells from one treated dish tell you about that dish, with more precision. They don't give you *n* = 6. Whatever you independently assigned to a treatment sets *n*. Pooling technical readings across runs produces confidence the experiment never earned.

→ `SP3.4`, `SP3.6`, `SP9.3`

### 5. We build for the bench.

Most statistical advice was written for trials with thousands of patients. At *n* = 4 things are different: normality checks can't reassure you, one animal can flip the conclusion, and the results that do reach significance tend to overstate the effect. That last point isn't a scandal. It's what selection on noisy estimates does. CurveBook says so where it matters and otherwise lets you work.

→ `SP7`

### 6. A fitted curve is a model, not a decoration.

Potency lives on the log scale. Zero concentration stays exactly zero. If your data never reach the plateau, CurveBook says the parameter is poorly determined and doesn't print an interval the data can't support. Comparing curves means comparing models, not eyeballing two lines.

→ `SP6` (`SP6.5`, `SP6.6` still provisional)

### 7. Nothing happens to your data unless you do it.

Outlier tools point at candidates. They never delete anything. Software can't tell a dropped pipette tip from a real responder, and you often can. Every exclusion, normalisation, or data-chosen cutpoint is your decision. Each one is written into the report, and the untouched result is always one click away.

→ `SP5`, `SP3.2`

### 8. Strong defaults, familiar methods one choice away.

"Everyone does it this way" is a habit, not a statistical argument. So CurveBook defaults to tests that don't assume equal variances, and controls the error rate across follow-up comparisons you'll read together. Each default says why it's there and where its evidence runs out. The familiar alternatives stay one click away, labelled with what they assume.

→ `SP4`, `SP8.4`

### 9. Every assumption in view. Every result a record.

A CurveBook result depends on your data and the choices you can see, and nothing else. It has no hidden tuning, no buried assumptions, and no surprises when you reopen last year's project. Saved files keep what actually ran, and the methods report describes what actually ran. When an extra quantity answers a question a *P* value can't, it appears with its assumptions printed beside it.

→ `SP8.1`, `SP4.3`, `SP9`

### 10. Explain once, then get out of the way.

You know your experiment better than any software does. CurveBook won't lecture you, block your work, or cover your results in warnings. It shows the data, fits your design, records your choices, and leaves the science to you.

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
| Your design picks the test (3) | The equal-variance *t* test checklist marks variances "Violated" from a variance test on the same data | `SPD5` |
| Data-chosen cutpoints are your decision (7) | ROC analysis always reports a data-driven "optimal" cutoff | `SPD12` |
| No equal-variance assumption by default (8) | Unpaired two-group tests and one-way ANOVA default to equal-variance methods | `SPD14` |
| Error-rate control for follow-up comparisons (8) | Post-hoc comparisons default to no correction | `SPD15` |
| No "Pass" badges (won't build) | Normality and variance checks show "Pass" when they do not reject | `SPD3` |
| No pre-filled equivalence bounds (won't build) | The two-group equivalence test pre-fills −0.5 to +0.5 | `SPD9` |

---

## Draft notes (remove before publishing)

- **This version** blends the earlier punchy statement with a plainer, first-person voice. It deliberately avoids naming statistical schools; tenet 9 describes behaviour instead.
- **Tenet 9 vs. `SP9`:** the statement says "with its assumptions printed beside it", while `SP9.2` requires a complement to show its prior. Align the wording in one place or the other before publishing.
- **Checked against the code (December 2026):** no effect-size magnitude labels, no observed-power output (`achieved_power` is power at the rounded-up planned *n*; see `SPD8`), and no minimum-*P* cutpoint search exist, so those lines hold today.
- **Tenet 6** depends on `SP6.5`/`SP6.6`, which are still provisional; confirm the wording before publishing.
- **Open:** whether the published version keeps the "Where we fall short" table (recommended) or only the paragraph above it.
