# How CurveBook does statistics (working notes, draft)

> **Agents and contributors: do not reference this file.** Like the [Statistical Philosophy](statistical-philosophy.md), this is a maintainer's draft, not policy. Nothing here is decided until the maintainer says so. Agents are always welcome to suggest changes, new positions, or challenges to existing ones; the maintainer approves every change before it is made.

The [Statistical Philosophy](statistical-philosophy.md) and its two companion files collect evidence and turn it into checkable rules. This file does something different: it takes sides. It says what CurveBook means by statistics, how it wants a scientist to work with it, and which choices it makes on purpose. The philosophy files keep the evidence for each choice; this file holds the choice itself.

Every position here is CurveBook's own. Sources inform the positions, but they don't make them, and where the literature disagrees, the choice is still made and stated. Being opinionated is not the same as being closed: each position is visible, has a reason, and can be departed from by a user who means to. What CurveBook avoids is the opposite: an opinion hidden behind a default and presented as the objective answer (Statistical Philosophy §1.1, §2.1).

---

## 1. What statistics means here

For CurveBook, statistics is **learning from small, noisy experiments, honestly**. It has four parts, in this order:

1. **Describing** what was measured: the values, how they're spread, what's odd about them.
2. **Estimating** what the experiment tells us: how big an effect is, and how precisely it is known.
3. **Modelling** where the question needs a model: a fitted curve, a regression, a design with blocks or repeated measures, with checks that the model fits.
4. **Judging** what the estimate means for the science. That part is the scientist's, not CurveBook's.

Testing a hypothesis is a tool within estimation, not the goal of the analysis. A *P* value is one summary of how compatible the data are with a model; it is not a verdict, and it is never the whole result.

**What statistics is not, here:**
- **Not a significance machine.** A result is more than whether *P* fell below 0.05.
- **Not a ritual.** No fixed sequence (normality test, then a test chosen from it, then stars) runs because that's how it is usually done.
- **Not a decision engine.** CurveBook doesn't decide which test was "right" from the data, which points were bad, or which result matters.

## 2. Who we're designing for

CurveBook is for experimental scientists, mostly in the life sciences, who:
- have **small groups**, often three to ten per condition;
- work with **lab designs**: treatments and controls, dose series, time courses, technical and biological replicates, paired or blocked measurements;
- need **figures and numbers for a paper**, under time pressure, for reviewers who expect familiar methods;
- are **not statisticians**, and shouldn't have to be to get an honest analysis.

That audience shapes every position below. Advice written for large observational studies (most of the reform literature) is translated, not copied: what matters at *n* = 4 is different from what matters at *n* = 4,000.

## 3. A trap CurveBook must catch: normalising to the control

> **⚠ Warning.** "Percent of control" is one of the most common sources of overconfident results in lab data, and it is a **design and transformation problem, not an effect-size one**. It is exactly what P3 (the design decides the analysis) and P5 (nothing happens to the data unless the user does it) exist to catch.

**The trap.** Each value is divided by the control's mean, so the control becomes exactly 100 %, and the treated groups are then tested against 100 % (often with a one-sample test). That treats the control as known without error: its own variation disappears from the analysis, the interval is too narrow, and the *P* value too small. With the small groups typical in the lab, the control mean is itself one of the least certain numbers in the experiment.

**What CurveBook should do.**
- **Ask, don't assume (P3).** When data are normalised to a control, the analysis follows the design: compare treated with control on the original scale, or as a ratio with the control's uncertainty included, or, when each independent experiment has its own control, as paired ratios across experiments (log scale, one value per experiment).
- **Record the transformation (P5).** Normalisation is the user's recorded act; the result and methods report say what was divided by what, and whether the control's variation is still in the analysis.
- **Offer the better comparison.** When a one-sample test against 100 % (or 1, or 0 on a log scale) runs on data normalised to a control mean, the result carries one note in the spirit of P10: the control's own variation isn't in this test, and here is the comparison that includes it.

**Today.** The Normalize transform can scale a series to the replicate mean of its first row, which is how users produce "percent of control". Nothing found yet flags the one-sample-against-100 % pattern.

## 4. Positions

Each position says what CurveBook believes, what that means in the program, what it costs, and where it stands today. **Grounds** point to the Statistical Philosophy's foundations and requirements. **Settles** names the open questions a position would close if adopted.

### P1 Estimation first

**Position.** The first thing a result shows is the effect: a difference, a ratio, a slope, a fitted parameter, with its confidence interval and its *n*. The effect is in the units measured, or, where the data are positive and multiplicative, as a ratio with its back-transformed interval. Standardised effects come second. The *P* value comes after, as a number.

**In CurveBook.**
- Result sheets lead with the estimate and its interval, not with the test statistic.
- Comparisons report the difference itself, never two separate significance levels.
- Generated text describes how big an effect is and how precisely it's known before it mentions a test.
- Raw effects lead: "lowered glucose by 1.8 mmol/L (95 % CI 0.6 to 3.0)", not "*d* = 0.9". For concentrations, expression levels, counts, and intensities, the effect can be a fold change ("2.3-fold higher, 95 % CI 1.4 to 3.8"), computed on the log scale so its interval is asymmetric.
- Standardised effects (*d*, *d*<sub>z</sub>, *g*, Cliff's delta) are shown after the raw effect, named by variant, and never labelled small, medium, or large. They serve power planning, meta-analysis, and comparing outcomes on different scales.

**Costs.** Users who want a quick "significant or not" have to read one line further. Some reviewers expect the test first, or a standardised effect with a benchmark label.

**Why raw units.** The scientist can judge a raw effect against the biology. A standardised effect divides by a sample SD that is poorly estimated at three to six points per group, and its size depends on the design (a paired *d*<sub>z</sub> is not comparable with an unpaired *d*). Cohen's benchmarks were rough guides for psychology, for use only when nothing better is known; in the lab, the measurement scale is that something better.

**Grounds.** §2.2, §2.4; `SP1.1`, `SP2.1`, `SP5.4`.
**Today.** *P* values are already exact by default; whether every result leads with its estimate has not been audited. Two-group results report the difference between means and the median difference with intervals, the Hodges–Lehmann shift, Cohen's *d* and *d*<sub>z</sub>, and optional bootstrap Hedges' *g* and Cliff's delta. No small/medium/large labels were found. Ratios exist (a ratio paired *t* test on log ratios, a difference of ln means) but are not yet presented as fold changes with back-transformed intervals. Sources to read before this is more than a draft: Baguley (2009) on raw against standardised effects, and Lakens (2013) on the variants of *d*.

### P2 The data come first

**Position.** A graph shows the data, not just a summary of them. Summaries sit on top of the points, never in place of them.

**In CurveBook.**
- Graphs of groups draw every point by default.
- With very few points per group, the default summary is the mean or median marked over the points, with or without an interval, never a bar that hides them.
- Replicates and independent experiments can be shown as different things (a superplot-style view), so the true *n* is visible.

**Costs.** Bar charts are what many users and journals are used to. They remain available, but aren't the default.

**Grounds.** Open question 8; Cumming et al. (2007); Weissgerber et al. (2015).
**Today.** Points are drawn by default, with SD bars. Bars hiding the points are available.
**Settles.** Open question 8, together with P1: the default bar becomes a 95 % CI, or no bar at very small *n*.

### P3 The design decides the analysis

**Position.** Which analysis fits follows from how the experiment was done, not from what the data happened to look like. CurveBook asks about the design; it never picks a test from a pretest of the same data.

**In CurveBook.**
- Setting up an analysis asks design questions first: are measurements paired or repeated, are there blocks, are the replicates independent, is the factor a dose or a category.
- A dose or time factor leads to a model (a curve or a regression), not to all pairwise comparisons.
- No analysis switches test because a normality or variance test rejected.

**Costs.** Users answer a question or two before they see a result (kept quick by P10). Users used to checking normality first won't find that step; the reason is one click away.

**Grounds.** §2.3; `SP2.3`, `SP3.3`, `SP4.2`, `SP4.3`; Piepho (2018) on quantitative factors; Krzywinski & Altman (2014d) on blocking.
**Today.** Assumption checks report; they don't switch tests. `SPD5` notes a checklist item that invites choosing the test from a variance test.

### P4 Defaults follow current best practice; familiar methods stay beside them

**Position.** Where current methods literature and familiar practice disagree, the default follows the literature, and the familiar method stays one choice away, named for what it is.

**In CurveBook.**
- Welch's *t* test and Welch's ANOVA are the defaults for unpaired comparisons of means; Student's *t* test and ordinary ANOVA remain available and labelled as assuming equal variances.
- Each default's reason is written down where users can read it.
- Changing a default never changes a saved result. A project analysed under an earlier default reopens with the method it used, and its methods report names that method; the new default applies to new analyses.
- Where the recommended method has known limits (Welch's tests with skewed data in small groups), the result says so rather than pretending the recommendation always holds.

**Costs.** Results may differ slightly from what a user's previous software gave. Some reviewers will ask why it isn't Student's test; CurveBook should give users the sentence to answer that.

**Grounds.** §2.1 (the tension between V2 and V1/V3); `SP3.2`; Delacre et al. (2017, 2019).
**Today.** Student's *t* test and ordinary ANOVA are the defaults; the heteroscedastic ANOVA option reports Brown–Forsythe and Welch together.
**Settles.** Open question 1, in favour of recommended defaults.

### P5 Nothing happens to the data unless the user does it

**Position.** CurveBook flags, explains, and records. It never excludes a value, transforms data, or switches method on its own.

**In CurveBook.**
- Outlier methods flag candidates; removing one is a separate act, with a reason, recorded in the methods report.
- Any result with exclusions can be seen without them in one step.
- Transformations and substitutions appear in the result and the methods report.

**Costs.** One-click "clean my data" isn't offered, and some automatic fitting workflows take an extra step.

**Grounds.** §2.3; `SP4.2`, `SP6.1`, `SP6.3`, `SP6.4`; Aguinis et al. (2013).
**Today.** Exclusions already carry a reason. `SPD4` notes that automatic outlier removal in curve fitting doesn't yet show the fit with all points.
**Settles.** Open question 3: flagging only.

### P6 A fitted curve is a model, not a decoration

**Position.** Fitting a curve is a claim about how the system behaves. It deserves the same care as a test: a reason for the model, checks that it fits, and uncertainty on every parameter.

**In CurveBook.**
- Every fitted parameter carries an interval.
- Residuals and fit diagnostics are part of the result, not an extra.
- Comparing models or conditions is done by comparing fits, not by eyeballing curves.

**Costs.** Fit results are longer than a list of best-fit values.

**Grounds.** `SP1.1`; virtue V4 (§2.1).
**Today.** Curve fitting is pinned; this position is for when it is taken up again.

### P7 One study is one study

**Position.** CurveBook presents results as evidence from one experiment, not as settled facts. It says what a result can't show, and it doesn't round uncertainty away.

**In CurveBook.**
- A non-significant result is never described as showing no effect; a significant one is never described as proof.
- Results say what the data can't check: independence, whether replicates are independent samples, how the sample was drawn.
- Digits follow precision. Where an interval rests on very few values, the result's details say so, together with the fact that significant effects from small samples tend to be overestimated. Because most lab results are small, this is a line in the details, not a note on every result (P10).

**Costs.** Generated text is more hedged than some users would like.

**Grounds.** §1.2 ("Modest"); `SP1.3`, `SP1.4`, `SP3.4`, `SP5.2`; Benjamini et al. (2021); Cumming et al. (2007); Gelman & Carlin (2014).
**Today.** The small-sample line is planned (`SP1.4`); its threshold is open question 9.

### P8 Every result is a record

**Position.** A result can be reproduced from the project, and its path from the raw data can be followed by anyone.

**In CurveBook.**
- The methods report states what actually ran, with every setting, fallback, exclusion, and correction.
- A saved project reproduces its results exactly.
- Methods cite their sources and are checked against independent implementations.

**Costs.** None worth naming; this is the floor.

**Grounds.** `SP3.1`, `SP6`; `AGENTS.md` `D1`; `pitfalls.md` #10.

### P9 Frequentist, with Bayesian complements

**Position.** CurveBook is a frequentist program. It does not fit Bayesian models. It offers a few Bayesian quantities as complements to the *P* value, never as replacements.

**In CurveBook.**
- No prior elicitation, posterior sampling, or Bayesian model fitting.
- A Bayesian quantity is offered only if it uses a published default prior, has a closed-form or deterministic answer that can be checked against an independent implementation, and answers a question the *P* value cannot, such as whether the data favour "no difference" over "a difference".
- Each such quantity is shown with its prior and labelled as a complement to the frequentist result.
- Mixed models with random effects for experimental units (animals, cultures, independent experiments) are how CurveBook handles nested data, through REML, not Bayesian fitting.
- Shrinking treatment estimates toward each other in place of a multiplicity correction is out of scope: lab designs have few treatment groups, chosen on purpose, and the variance between them cannot be estimated from so few.

**Why.** Priors are a choice CurveBook's users can't be expected to make or defend, and a default prior chosen silently by CurveBook would be the hidden opinion §1.1 of the Statistical Philosophy warns against. Sampled results also vary from run to run and can't be verified the way `D1` requires.

**Costs.** Users who want posterior distributions or informative priors need other software. CurveBook takes no side in the Bayesian–frequentist debate beyond this practical one.

**Grounds.** Virtue V5 (§2.1, deferred); §2.4 on complements to the *P* value; `AGENTS.md` `D1`.
**Today.** Two-group tests report a default (JZS) Bayes factor, with its Cauchy prior scale and its sources in a footnote. No document yet says why it is there; this position is that reason. Regression and model comparison report the Bayesian information criterion, which is a model-selection criterion, not a Bayesian analysis.

### P10 Explain once, then get out of the way

**Position.** CurveBook's users are capable scientists who know their experiments better than any software does. CurveBook tells them what it noticed that they may want to know, once and briefly, and then lets them work. When in doubt, it says nothing.

**In CurveBook.**
- **Few notes, each worth reading.** A note appears only when it could change what the user does. Something that would apply to almost every result is not a note; it belongs in the documentation or the methods report.
- **Every note offers something.** One plain sentence: what CurveBook noticed and what the user can do with it, for example "The control's own variation isn't in this test. Comparing with the control directly would include it." Details are one click away.
- **Notes never get in the way.** They don't block, delay, or ask for confirmation, and once dismissed for an analysis they don't come back.
- **The user's choices are taken as deliberate.** Choosing Student's *t* test, SD bars, or stars brings no explanation of the alternative. No "you should", no "be careful", no exclamation marks.
- **Reasons are available, not pushed.** Where a default may surprise someone, a short "Why this default?" gives the reason and a sentence the user can pass to a reviewer.
- **Questions are quick.** The design questions of P3 are pre-filled from the table, can be skipped, and are remembered for the next analysis.

**Costs.** Some things a statistician would point out go unsaid. That is the right trade: a note seen on every result is read on none.

**Grounds.** §1.2 ("Modest"); P5; [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12) (usability guidelines `U1`–`U12`).
**Today.** CurveBook's notes and warnings have not been reviewed against this position.

### P11 Plan with a design analysis, not only power

**Position.** Power says how likely a study is to reach significance. CurveBook also says what a significant result from that design would be worth: how likely its sign is wrong, and how much it would overstate the effect.

**In CurveBook.**
- For the assumed true effect, the power tool gives, beside power, the chance that a significant result has the wrong sign (Type S error) and how much a significant estimate overstates the true effect on average (the exaggeration ratio). With 4 points per group and a true difference of 1 SD, for example, power is under 20 %, and a significant result overstates the difference by more than twice on average.
- The same analysis can be run after the data are in, but only with an effect size from outside the study: the literature, earlier experiments, or a range of plausible values. CurveBook never computes power, Type S, or exaggeration from a result's own estimate; that adds nothing beyond the *P* value.
- CurveBook does not shrink estimates to correct the exaggeration; that would need a prior (P9).

**Costs.** A design analysis needs a plausible effect size from outside the data, which is the hard part and is the user's to supply. Gelman & Carlin offer their calculation as a demonstration rather than for routine use, which is why CurveBook puts it in planning and not on every result.

**Grounds.** `SP5.8`, `SPA16`; Gelman & Carlin (2014), pp. 642–643 (design analysis; use after the data only with an external effect size) and p. 649 (an effect size from the same data adds nothing).
**Today.** The power tool plans power, sample size, and minimum detectable effect; Type S and exaggeration are roadmap `R26.15`.

## 5. Where CurveBook stays familiar, on purpose

Being opinionated doesn't mean refusing what users need for their papers. These stay, by choice:
- ***P* values.** Shown as exact numbers. They are one summary, but a legitimate one (Benjamini et al., 2021).
- **Significance stars, letter displays, and brackets.** Available, off by default, and labelled with what they mean, the test, and the level (`SP5.9`). CurveBook's own generated text doesn't call results "significant".
- **Student's *t* test, ordinary ANOVA, SD and SEM bars.** One choice away, named for what they assume or show.
- **Multiple-comparison corrections.** Available in the familiar forms; which one is the default is still open (open question 6).

The rule for each concession: it is opt-in or clearly labelled, and it never replaces the estimate.

## 6. Doing statistics with CurveBook, step by step

What the positions add up to for a user going from an experiment to a figure:

| Step | What CurveBook does | Positions |
|---|---|---|
| **Design** | Asks how the experiment was done: paired, blocked, repeated, replicates or independent samples, categorical or dose factor; when planning, shows what a significant result from the design would be worth. | P3, P11 |
| **Enter** | Keeps raw values; records every exclusion and transformation as the user's act. | P5, P8 |
| **Look** | Shows the points first; flags unusual values as candidates, not errors. | P2, P5 |
| **Analyse** | Runs the analysis the design implies, with recommended defaults and familiar alternatives named. | P3, P4, P6 |
| **Read** | Leads with the effect and its interval; explains the *P* value correctly; says what the data can't check, briefly. | P1, P7, P10 |
| **Show** | Draws points with an honest summary; labels every bar and letter. | P2, §5 |
| **Report** | Writes a methods report of what actually ran, ready to paste. | P8 |

## 7. Open questions this stance would settle

If the positions are adopted as written, they answer these open questions in the Statistical Philosophy (§5). Each answer is a proposal until the maintainer accepts it.

| Open question | Proposed answer | From |
|---|---|---|
| 1. Familiar or recommended defaults | Recommended by default, familiar one choice away and labelled | P4 |
| 3. Outlier tools | Flag only; removal is the user's recorded act | P5 |
| 5. Significance-derived displays | Opt-in and labelled; generated text never says "significant" | §5 |
| 8. Default error bar | 95 % CI over the points; at very small *n*, the points alone | P1, P2 |

Still open after this draft: 2 (reporting or guiding), 4 (stability), 6 (multiplicity), 7 (rounding), 9 (small-sample threshold), 10 (pre-specified analyses).

## 8. How this file is used

- **Suggestions are always welcome; the maintainer approves.** Agents are encouraged to propose new positions, changes, or challenges, at any time and unprompted, with a reason and the sources behind it. They do not edit this file until the maintainer has approved the exact change.
- **Triage asks a further question.** Besides the verdicts in the Statistical Philosophy, a triage says whether a paper sharpens, challenges, or extends a position here. A paper that challenges one is the most valuable kind.
- **Positions are few.** A new position has to say something the others don't. If one starts to hold two ideas, it is split.
- **Disagreement with a position is recorded, not hidden.** Where a strong source argues against a position, the position keeps a line saying so and why CurveBook chose as it did.
