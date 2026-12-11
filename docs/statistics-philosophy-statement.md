# ⚠️ DRAFT — CurveBook Statistical Philosophy Statement ⚠️

> [!WARNING]
> **THIS IS A DRAFT. IT IS NOT POLICY, NOT PUBLISHED, AND NOT A DESCRIPTION OF WHAT CURVEBOOK DOES TODAY.**
>
> - **Do not cite, link to, or follow anything here.** Agents and contributors: treat this file as a maintainer's working draft only.
> - **Several claims below are not yet true of the shipped app.** See [Where CurveBook falls short today](#where-curvebook-falls-short-today).
> - The `SP`/`SPD` IDs point to the working notes in [`statistical-philosophy.md`](statistical-philosophy.md), which is itself a draft.
> - Remove the IDs, crate names, and this banner before any version is published (Tier 1 pages carry none of them).

---

## Learning from small, noisy experiments, honestly

Statistical software is never neutral. Every default is a claim about what matters. Most lab software hides its opinions behind fifty-year-old habits: bars instead of points, equal variances assumed, outliers quietly dropped, asterisks instead of estimates.

CurveBook is opinionated on purpose.

### 1. Show the data. Every time.

Bar charts of mean ± SEM hide outliers, skew, and tiny samples while exaggerating separation. Summaries sit over the individual observations, never in place of them. If a group has three measurements, show three points; don't dress them up as an error bar.

→ `SP2.1`, `SP2.2`

### 2. Lead with the effect, not the asterisk.

Science asks how big and how precise, not whether a number crossed 0.05. Estimates and confidence intervals come first, in the units you measured. Exact *P* values follow as continuous numbers: never as proof of importance, never as evidence of no effect, and never replaced by bare stars.

→ `SP1`

### 3. Your design picks the test. Never your data.

Switching tests after a normality or variance pretest on the same sample breaks the inference that follows. Paired, blocked, nested, and repeated-run analyses follow how the experiment was done, not what one noisy sample happened to look like.

→ `SP3.1`, `SP3.2`, `SP3.4`

### 4. Technical replicates are not independent experiments.

Six wells from one treated dish measure that one dish more precisely; they do not give you *n* = 6. Whatever was independently assigned to a treatment sets *n*. Pooling raw technical readings across runs manufactures certainty.

→ `SP3.4`, `SP3.6`, `SP9.3`

### 5. Small experiments are not small clinical trials.

Advice written for trials of 4,000 misfires at *n* = 4. At bench sample sizes, normality checks cannot reassure you, one observation can flip a conclusion, and significant estimates systematically overstate the true effect. We build for the bench.

→ `SP7`

### 6. A fitted curve is a model, not decoration.

Potency belongs on the log scale. Zero concentration stays at exactly zero. When the data lack the plateau needed to pin down an asymptote, CurveBook flags the parameter as ambiguous rather than print an interval the data cannot support. Comparing curves means comparing models, not eyeballing lines.

→ `SP6` (`SP6.5`, `SP6.6` still provisional)

### 7. Nothing happens to your data unless you do it.

Outlier tools flag candidates; they never delete observations on their own. Software cannot tell a dropped pipette tip from a genuine responder. Every exclusion, normalisation, or data-selected cutpoint is something you choose, recorded in the report, with the untouched result one choice away.

→ `SP5`, `SP3.2`

### 8. Strong defaults. Familiar methods one choice away.

Convention is a weak statistical argument. CurveBook defaults to Welch's tests rather than assuming equal variances, and to family-wise error control for follow-up comparisons read together. Each default states why it was chosen and where the evidence runs out. Familiar alternatives stay one choice away, named for what they assume.

→ `SP4`, `SP8.4`

### 9. A frequentist core. Every result is a record.

No hidden priors, no black-box tuning, and no silent shifts when you reopen last year's project. Saved files keep what ran, and methods reports describe what actually executed. Bayesian complements appear only with a published default prior, and only when they answer a question a *P* value cannot.

→ `SP8.1`, `SP4.3`, `SP9`

### 10. Explain once, then get out of the way.

You know your experiment better than any software does. CurveBook doesn't lecture, block your work, or plaster warning banners across every result. It shows the data, fits your design, records every choice, and leaves scientific judgement to you.

→ `SP10`

---

## Hard lines: what CurveBook refuses to build

- ✕ No automatic test switching driven by a normality or variance check on the same data.
- ✕ No "Pass" badge for an assumption a test merely failed to reject.
- ✕ No silent outlier removal and no one-click "clean my data" button.
- ✕ No "small / medium / large" labels pasted onto effect sizes regardless of the biology.
- ✕ No post-hoc power computed from a finished study's observed effect.
- ✕ No result view that hides the non-significant comparisons in a family.
- ✕ No pre-filled equivalence bounds and no minimum-*P* cutpoint finder.

→ `SP3.2`, `SP3.5`, `SP5`, `SP7.3`, `SP8`, `SP11.1`, Appendix A

---

## Where CurveBook falls short today

We publish our own gaps. Each item below contradicts a line above and is tracked as a deviation until it is fixed.

| Statement says | CurveBook today | Deviation |
|---|---|---|
| Show 95 % CIs over the points (1) | New group graphs default to SD bars | `SPD13` |
| Your design picks the test (3) | The Student's *t* checklist marks variances "Violated" from a variance test on the same data | `SPD5` |
| Data-selected cutpoints are your choice (7) | ROC analysis always reports a data-driven "optimal" cutoff | `SPD12` |
| Welch's tests by default (8) | Unpaired two-group tests and one-way ANOVA default to Student's *t* and ordinary ANOVA | `SPD14` |
| Family-wise control by default (8) | Post-hoc comparisons default to no correction | `SPD15` |
| No "Pass" badges (hard lines) | Normality and variance checks show "Pass" when they do not reject | `SPD3` |
| No pre-filled equivalence bounds (hard lines) | The two-group equivalence test pre-fills −0.5 to +0.5 | `SPD9` |

---

## Draft notes (remove before publishing)

- **Clean-up from the pasted version:** dropped the duplicated "1. 01" numbering; cut "Here is our stance" and "out of thin air"; "census" → "We build for the bench"; "honest software flags … omits the fabricated interval" → "CurveBook flags … rather than print an interval the data cannot support"; tenet 8 shortened to two examples under a new heading; "deterministic complements" spelled out as Bayesian complements with a published default prior; added the "Pass" badge hard line.
- **Checked against the code (December 2026):** no effect-size magnitude labels, no observed-power output (`achieved_power` is power at the rounded-up planned *n*; see `SPD8`), and no minimum-*P* cutpoint search exist, so those hard lines hold today.
- **Tenet 6** depends on `SP6.5`/`SP6.6`, which are still provisional; confirm the wording before publishing.
- **Open:** whether the published version keeps the "falls short today" table (recommended) or waits until `SPD13`–`SPD15` and `SPD9` are fixed.
