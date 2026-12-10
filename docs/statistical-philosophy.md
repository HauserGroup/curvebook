# CurveBook Statistical Philosophy (working notes)

> **Agents and contributors: do not reference this file.** The Statistical Philosophy is a maintainer's working notes, not policy, and it is not a reference for anything yet. Do not cite, link to, or follow anything here as a rule, and do not treat anything missing from it as a decision. The binding rules are in the documents listed in [§4](#4-where-the-rules-live-today); cite those instead.

The Statistical Philosophy sets out how CurveBook should handle statistics: which analyses it offers, how it presents results, and how it chooses defaults. It describes the target, not the current state, and it has three levels:
1. **Philosophy:** what CurveBook should be, and the foundations that justify it (§1–2).
2. **Principles:** what follows from the philosophy (§3, `SP1`, `SP2`, …).
3. **Requirements:** concrete, checkable points under each principle (§3, `SP1.1`, …).

How requirements are implemented belongs in the roadmap. How results are drawn belongs in the figure spec, and how the interface behaves belongs in [`interface-design.md`](interface-design.md).

---

## 1. Vision

### 1.1 Why a statistics program needs a philosophy

Most statistics are done by people who are not statisticians, using general methods that someone else chose and tuned. In that sense statistics is partly a science of defaults (Gelman & Hennig, 2017, their §2.1). CurveBook supplies those defaults, so every default is a statistical decision made on the user's behalf.

Gelman and Hennig name the risk directly. Software that presents the default analysis as one click away tempts users with simplicity, and it also suggests that one correct method exists and that taking the user's choices away makes the result objective. It does not:
- even a one-click analysis depends on choices about how the data are coded and which values are excluded, and those choices can move *p*-values and confidence intervals a long way;
- a method that needs no tuning still makes assumptions, and choosing a method *because* it needs no tuning is itself a decision (Gelman & Hennig, 2017, their §2.1).

The Statistical Philosophy exists so that CurveBook's defaults are justified, visible, and open to criticism, rather than presented as the objective answer.

### 1.2 What CurveBook should be

CurveBook should give scientists results they can trust and the context to judge them.

- **Trustworthy.** Every number is right, and anyone can check that it is: methods cite their sources and are verified against independent implementations.
- **Honest about uncertainty.** Results lead with estimates and how precisely they are known, not with whether a threshold was crossed. Comparisons are reported directly, never inferred from significance or from overlapping error bars.
- **Transparent.** Every default has a stated reason, every result says what actually ran, and every change to the data (an exclusion, a transformation, a substituted test) is the user's visible, recorded act.
- **Respectful of the scientist's judgement.** CurveBook reports what it checked, explains what it found, and states what it could not check; the scientist decides. It never makes an analysis look objective by hiding the choices behind it.
- **Deliberate about defaults.** Defaults are chosen deliberately, and each states its reason. Whether they follow familiar practice or current recommendations where the two differ is open question 1.

---

## 2. Foundations

### 2.1 Virtues, not "objectivity" (Gelman & Hennig, 2017)

#### The argument

Gelman and Hennig argue that "objective" and "subjective" are unhelpful labels in statistics. They are used both to describe and to praise or condemn, and the pressure to *appear* objective leads researchers to hide decisions that cannot be made automatically. They propose replacing the two words with a set of virtues. Several relate to objectivity (transparency, consensus, impartiality, correspondence to observable reality), two relate to subjectivity (awareness of multiple perspectives and of context dependence), and one relates to both (investigation of stability). These virtues do not oppose each other, so an analysis can aim for all of them at once.

Their position on probability is pluralist. They do not claim that one school (frequentist, subjectivist Bayesian, objectivist Bayesian, or falsificationist Bayesian) is correct. They ask instead that each analysis be transparent about which interpretation it uses (their §5).

#### The seven virtues and what each means for CurveBook

The virtue names and numbers follow Gelman and Hennig's Table 1. The right-hand column is CurveBook's reading, not theirs.

| Virtue | In the paper | What it asks of CurveBook |
|---|---|---|
| **V1 Transparency** | Clear definitions; following agreed protocols; full communication of reasoning, procedures, assumptions, and limitations. | Every default has a stated reason. Results and methods reports say what actually ran, including fallbacks, exclusions, and settings. Data exclusions leave a visible, recorded trail from the raw data to the reported result. |
| **V2 Consensus** | Accounting for existing knowledge; following generally accepted rules where possible and reasonable; giving rationales. | Methods cite their sources. Defaults follow generally accepted methods, and any departure from accepted practice is stated and justified. |
| **V3 Impartiality** | Considering competing views; removing biases that could distort the intended interpretation; openness to criticism. | No analysis is shaped by the result the user hopes for: test directions and comparisons are chosen before the data are seen. Results can be checked independently (open code, independent oracles). |
| **V4 Correspondence to observable reality** | Connecting concepts and models to observables; stating conditions for reproduction, testing, and falsification. | Models come with checks against the data (residuals, assumption diagnostics, goodness of fit). A saved project reproduces its results exactly. |
| **V5 Awareness of multiple perspectives** | Different stakeholders hold different information and viewpoints. | Where reasonable methods disagree, CurveBook can show more than one (for example a *p*-value alongside a Bayes factor) without presenting either as the objective answer. |
| **V6 Awareness of context dependence** | Results depend on context and aims; honesty about the researcher's position and goals. | CurveBook cannot know the scientist's aims, so it reports and explains rather than choosing for them. This is the basis of the diagnostics-only checklist. |
| **V7 Investigation of stability** | Consequences of alternative decisions and assumptions; variability and reproducibility of conclusions on new data. | Users can see how a conclusion changes under reasonable alternative choices (another test, with or without excluded points, another transformation). This is the least developed virtue in CurveBook today. |

#### Practices the virtues warn against

Gelman and Hennig list common problems in published work (their §6.2). Several are things software can make easier or harder. The Statistical Philosophy should aim to make each of these harder:
- presenting an analysis that depended on the data without saying that exploration and selection took place;
- choosing a method because it needs no tuning, so that it *seems* objective;
- choosing a method because it "makes no assumptions", when every method treats the data in some assumed way (nonparametric tests included);
- using a standard method without considering whether it suits the situation;
- departing from a standard method without saying why.

#### The tension the virtues expose

The virtues can pull against each other, and Gelman and Hennig say so (their §3.4). For CurveBook the sharpest case is the choice of defaults:
- **V2 (consensus)** can support *familiar* defaults: the methods scientists already know and reviewers expect.
- **V2 read through current methods literature, with V3 and V1,** can support *recommended* defaults, even where they are less familiar.

Error bars are a concrete example. SD, SEM, and confidence-interval bars are all common, none is intuitive, and readers often misjudge what each shows; yet Krzywinski and Altman (2013b) expect all three to stay in use because of convention.

The virtues do not settle which reading wins. They require that whichever choice is made is stated, with its reason (V1).

### 2.2 Compare estimates, not significance (Gelman & Stern, 2006)

#### The argument

Gelman and Stern point out an error separate from the familiar ones (that significance is not importance, and that any threshold is arbitrary). A change from "significant" to "not significant" is often not itself significant: large differences in significance levels can come from small, unremarkable differences in the underlying estimates.

Their numerical example: two independent studies estimate effects of 25 ± 10 and 10 ± 10 (estimate ± standard error). The first is significant at the 1 % level and the second is not, so it is tempting to say the studies disagree. But the difference between them is 15 with a standard error of about 14, nowhere near significant. A third, much larger study estimating 2.5 ± 1.0 reaches the same significance level as the first, yet its estimate is far closer to the second's.

Their remedy is to analyse the comparison itself: look at the estimate of the difference and its uncertainty, not at the difference between two significance levels. They also show that a graph shading each estimate by its significance level misleads, where a graph of estimates with their standard errors shows the real pattern (their Figure 2). And they note that confidence intervals alone do not fix the problem if readers still check only whether each interval includes zero (their §5).

#### What it asks of CurveBook

- **When the question is whether two effects differ, report the difference.** For example, in a two-way design the interaction, or a contrast of differences, answers the question; two separate pairwise *p*-values do not.
- **Show estimates with their uncertainty.** Graphs and result sheets lead with estimates and intervals, not significance categories. Exact *p*-values and opt-in stars already point this way.
- **CurveBook's own wording never infers a difference from a change in significance.** Generated text such as methods reports and checklist explanations must never say or imply "A was significant and B was not, so A and B differ".
- **Significance-derived summaries carry this risk by construction.** Compact letter displays group means by pairwise significance, so two means can share no letter while neither differs significantly from a third. Significance brackets on graphs invite the same reading. Both are useful, but the Statistical Philosophy needs a position on how they are offered and labelled.

The first three points are requirements `SP2.1`, `SP1.1`, and `SP2.2` in [§3](#3-principles-and-requirements); the fourth is open question 5.

---

## 3. Principles and requirements

Each principle (`SP1`, `SP2`, …) has a statement and a rationale tying it to the foundations. Under it, numbered requirements (`SP1.1`, …) are concrete and checkable, and cover only what CurveBook computes, reports, and chooses. Requirements have not yet been audited against the code; known gaps are listed in [§6](#6-deviations).

### 3.1 SP1 Results show their uncertainty

**Statement.** Every result is presented as an estimate with error, never as an exact value.
**Rationale.** Virtues V1 and V4; Gelman and Stern (2006); Krzywinski and Altman (2013a).

- **SP1.1 Every estimate carries its uncertainty.** Each estimate a result reports (a mean, difference, slope, fitted parameter, or effect size) MUST appear with its uncertainty (a confidence interval or standard error) and the number of observations it rests on, in the result sheet and in generated text. Where no uncertainty can be computed, the result says so rather than showing the estimate alone (Krzywinski & Altman, 2013a; Gelman & Stern, 2006). *Check: planned audit of result tabs per analysis.*
- **SP1.2 Describing is not inferring.** Every spread quantity is labelled as describing the data (SD, IQR, range) or as the precision of an estimate (SEM, confidence interval). Result labels and generated text never use a bare "±" or "error" without naming which (Krzywinski & Altman, 2013a). In a survey of one journal's 2012 figures, 5 % of panels with error bars did not say which kind they showed (Krzywinski & Altman, 2013b). Graphs follow the figure spec's rule that error bars say what they are (`F4.5`, draft PR #313). *Check: review.*
- **SP1.3 Shown precision matches known precision.** The default number of digits shown for an estimate SHOULD follow its uncertainty, so an estimate is not displayed as more exact than it is. Stored values, copies, and exports keep full precision (`I6.10`). *Check: planned (`SPD1`); the rounding convention is open question 7.*
- **SP1.4 Small samples are flagged.** When an estimate's uncertainty rests on very few observations, the result says so, because the uncertainty estimate itself is then unstable: a 95 % confidence interval for a mean extends about four standard errors either side of it at *n* = 3, and about two once *n* exceeds 15 (Krzywinski & Altman, 2013b). *Check: planned; the threshold is open question 9.*

### 3.2 SP2 Comparisons are reported directly

**Statement.** When the question is whether results differ, CurveBook reports the difference itself.
**Rationale.** Gelman and Stern (2006); Krzywinski and Altman (2013b).

- **SP2.1 Report the comparison itself.** When the question is whether groups differ, the result gives the estimate of the difference with its confidence interval (and its *P* value where a test is run), and a graph of the difference is available. How far error bars overlap is never offered as evidence of a difference: whether two bars overlap says little about the *P* value. With 10 observations per group, SEM bars that just touch correspond to *P* ≈ 0.17, and 95 % confidence-interval bars can overlap by about half and still give *P* < 0.05 (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). *Check: review; estimation plots (Gardner–Altman and Cumming layouts) already draw the difference.*
- **SP2.2 Generated text never infers a difference indirectly.** Methods reports, checklist text, and other wording CurveBook generates never conclude that groups differ because one comparison is significant and another is not, or because error bars do or do not overlap (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). *Check: review of `methods_report` wording.*
- **SP2.3 The comparison matches the design.** For paired or repeated measurements, the comparison reported is the within-subject difference with its confidence interval, not a comparison computed as if the groups were independent, which can hide a clear paired effect (Krzywinski & Altman, 2013b). How pairs are drawn (for example, lines joining each pair) belongs in the figure spec. *Check: planned audit of paired analyses.*

### 3.3 SP3 Every choice is visible

**Statement.** Every choice that shapes a result is stated, recorded, and justified.
**Rationale.** Virtues V1 (transparency) and V3 (impartiality); Gelman and Hennig's warning against hiding decisions to appear objective (2017, their §2.1 and §6.2).

- **SP3.1 Results say what ran.** A result and its methods report state the method that actually executed, including any fallback, approximation, and the settings used, not the method that was requested (virtue V1; `pitfalls.md` #10). *Check: review.*
- **SP3.2 Changes to the data are recorded acts.** Excluding a value, transforming data, or substituting one test for another is a visible act of the user that the result and its methods report record, so the path from raw data to reported result can be retraced (virtue V1; Gelman & Hennig, 2017, their §6.2). *Check: review.*
- **SP3.3 Defaults state their reason.** Each statistical default (test, correction, interval type, error bar) has a stated reason in CurveBook's documentation, including where a familiar default is kept against current recommendations (virtues V1 and V2; open question 1). *Check: review.*
- **SP3.4 Hypotheses are fixed before the data are seen.** A one-sided test's direction, and the comparisons a family of tests covers, are set in advance; CurveBook never chooses them from the observed data (virtue V3; `pitfalls.md` #10; Krzywinski & Altman, 2013c). *Check: review.*
- **SP3.5 Say what cannot be checked.** Results list the assumptions the data cannot test, such as independence of observations and random or representative sampling, as informational checklist items alongside the assumptions CurveBook does test (Krzywinski & Altman, 2013a; virtue V6). *Check: planned per-analysis checklist tests (`SPD2`).*
- **SP3.6 The reference distribution is stated.** Where a result uses an approximation instead of the exact reference distribution (for example, a normal approximation in place of the *t* distribution), the result and its methods report say so. The difference matters at small *n*: for a one-sample test with *n* = 5 and *t* = 1.98, the *t* distribution gives *P* = 0.119 and the normal approximation *P* = 0.048 (Krzywinski & Altman, 2013c). *Check: review.*
- **SP3.7 A *P* value carries its assumptions.** Each test result names the assumptions its *P* value rests on (for example, normality and equal variances), so that "if the model's assumptions hold" has a stated meaning for that result (Krzywinski & Altman, 2013c). *Check: review.*

### 3.4 SP4 The scientist decides

**Statement.** CurveBook informs the scientist's judgement; it does not replace it.
**Rationale.** Virtue V6 (context dependence): CurveBook cannot know the scientist's aims, so it cannot choose for them.

- **SP4.1 Report, don't prescribe.** Assumption checks report what was tested and what was found, and explain it; they never recommend a replacement test, an exclusion, or a transformation (virtue V6; the diagnostics-only checklist, `R9.7`). Whether an explanation may say what a failed assumption does to *this* result is open question 2. *Check: review.*
- **SP4.2 Nothing changes on its own.** CurveBook never switches test, excludes values, or transforms data by itself on the basis of what the data show; every such change is the user's act (`SP3.2`) (virtues V3 and V6; Gelman & Hennig, 2017, their §2.1). *Check: review.*

### 3.5 SP5 Results are explained for what they are

**Statement.** CurveBook's explanations say what each number means, and no more.
**Rationale.** Virtue V1(a): clear and unambiguous definitions of concepts.

- **SP5.1 *P* values are described correctly.** CurveBook's explanations describe a *P* value as the probability of a result at least as extreme as the one observed if the null hypothesis and the model's assumptions hold. They never describe it as the probability that the null hypothesis is true, or that a result is "due to chance" (Krzywinski & Altman, 2013c). *Check: review; the user guide already defines* P *values this way.*
- **SP5.2 Statistical significance is not importance.** CurveBook never presents a statistically significant result as important, or a non-significant one as unimportant or as evidence of no effect; importance is judged from the estimate and its interval (Gelman & Stern, 2006; Krzywinski & Altman, 2013c). Whether CurveBook's own text uses the word "significant" is open question 5. *Check: review.*
- **SP5.3 Intervals are described correctly.** CurveBook's own explanations (tooltips, guides, generated text) state what a confidence interval means. A 95 % interval can be read as the set of values compatible with the data under the model: the values a test at the 0.05 level would not reject (Krzywinski & Altman, 2013c). Explanations never suggest that an interval predicts where a replication's mean will fall: a 95 % interval captures the mean of a new sample less often than 95 % of the time (Krzywinski & Altman, 2013b). *Check: review; the user guide already uses the compatibility reading.*

---

## 4. Where the rules live today

Until the Statistical Philosophy is adopted, these documents hold the binding rules. Each already serves one or more of the virtues above.

| Where | What it says | Virtues |
|---|---|---|
| [`AGENTS.md`](../AGENTS.md#1-hard-rules-must) `D1` | How statistics code is checked: every routine cites a source, defines its edge cases, and is tested against an independent oracle. This is about getting results right, not about which analyses to offer or how to present them. | V2, V3, V4 |
| [`statistics-implementation.md`](implementation/statistics-implementation.md) | The developer guide for `crates/math` and `crates/stats`: which methods exist and what they cite. [Section 6](implementation/statistics-implementation.md#6-plain-language-analysis-checklists--verification-standard) holds the one real policy statement, a diagnostics-only checklist (`R9.7`). Each result reports its assumption checks, but never recommends switching tests, excluding data, or transforming. | V1, V4, V6 |
| [`pitfalls.md` #10](pitfalls.md#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) | The methods report describes the method that actually ran, including any fallback. One-sided tests use a direction chosen in advance, never the direction the data happened to show. | V1, V3 |
| [`interface-design.md` I6.10](interface-design.md#6-micro-copy-and-labels) and [`file-formats.md`](file-formats.md) (`show_significance_stars`) | Exact *p*-values by default; significance stars are opt-in. | Gelman & Stern |
| [`interpreting-results.md`](reference/interpreting-results.md) | The user-facing guide: *p*-values, confidence intervals, S-values, and equivalence testing (TOST) instead of reading a large *p*-value as "no difference". | V1, Gelman & Stern |
| [`verification.html`](verification.html) | The public page on how results are checked (NIST benchmarks, R oracles). | V1, V3 |

---

## 5. Open questions

These need a decision before the Statistical Philosophy becomes a reference.

1. **Familiar or recommended defaults (V2 against V1 and V3).** Examples: Student's or Welch's *t* test as the unpaired default; ordinary or Welch's ANOVA; whether normality tests are offered as a step that picks the test.
2. **Reporting or guiding (V6 against V1).** Whether a checklist item may say what a failed assumption does to *this* result (for example "the *p*-value may be too small") without naming a replacement test.
3. **Outlier tools (V1 and V7).** Whether outlier methods only flag points, with removal always a separate, visible, recorded act that the methods report states.
4. **Stability (V7).** Whether and how CurveBook shows a result under reasonable alternative choices.
5. **Significance-derived displays (Gelman & Stern).** How compact letter displays and significance brackets are offered and labelled, and whether CurveBook's own text ever uses the word "significant".
6. **Multiplicity.** Whether a family of comparisons is corrected by default, which correction is the default, and why.
7. **Rounding convention for `SP1.3`.** How many digits an estimate shows given its uncertainty (for example, rounding the estimate to the decimal place of the uncertainty's second significant digit), and which source the convention rests on.
8. **Default error bar.** Which uncertainty a mean is shown with by default; how bars are drawn and labelled belongs in the figure spec. Today graphs default to SD bars (`ErrorBarMetric::Sd` in `crates/doc/src/graph.rs`). SD bars describe how spread out the data are, but individual points are drawn by default, so they partly repeat what the points show. SEM bars are the shortest and the most often misread. 95 % confidence-interval bars show how precisely each mean is known, which matches `SP1.1` (Krzywinski & Altman, 2013b). This is an instance of open question 1.
9. **Small-sample threshold for `SP1.4`.** Below what *n* a result flags its uncertainty estimate as unstable, and which source the threshold rests on.

---

## 6. Deviations

Known gaps between a requirement and the code, one line each, to be specified when the work is planned.

| ID | Requirement | Gap |
|---|---|---|
| `SPD1` | SP1.3 | Digits shown are a fixed per-analysis setting, not derived from each estimate's uncertainty. |
| `SPD2` | SP3.5 | No analysis's checklist states independence of observations or the sampling assumption, apart from a note on AUC standard errors. |

---

## References

- **Gelman, A. & Hennig, C. (2017).** Beyond subjective and objective in statistics (with discussion). *Journal of the Royal Statistical Society: Series A (Statistics in Society)* **180**(4), 967–1033. <https://doi.org/10.1111/rssa.12276>
- **Gelman, A. & Stern, H. (2006).** The difference between "significant" and "not significant" is not itself statistically significant. *The American Statistician* **60**(4), 328–331. <https://doi.org/10.1198/000313006X152649>
- **Krzywinski, M. & Altman, N. (2013a).** Importance of being uncertain. *Nature Methods* **10**(9), 809–810. <https://doi.org/10.1038/nmeth.2613>
- **Krzywinski, M. & Altman, N. (2013b).** Error bars. *Nature Methods* **10**(10), 921–922. <https://doi.org/10.1038/nmeth.2659>
- **Krzywinski, M. & Altman, N. (2013c).** Significance, *P* values and *t*-tests. *Nature Methods* **10**(11), 1041–1042. <https://doi.org/10.1038/nmeth.2698>
