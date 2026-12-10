# CurveBook Statistical Philosophy (working notes)

> **Agents and contributors: do not reference this file.** The Statistical Philosophy is a maintainer's working notes, not policy, and it is not a reference for anything yet. Do not cite, link to, or follow anything here as a rule, and do not treat anything missing from it as a decision. The binding rules are in the documents listed in [§4](#4-where-the-rules-live-today); cite those instead.

The Statistical Philosophy sets out how CurveBook should handle statistics: which analyses it offers, how it presents results, and how it chooses defaults. It describes the target, not the current state, and it has three levels:
1. **Philosophy:** what CurveBook should be, and the foundations that justify it (§1–2).
2. **Principles:** what follows from the philosophy (§3, `SP1`, `SP2`, …).
3. **Requirements:** concrete, checkable points under each principle (§3, `SP1.1`, …).

How requirements are implemented belongs in the roadmap. How results are drawn belongs in the figure spec, and how the interface behaves belongs in [`interface-design.md`](interface-design.md).

**How this document is written.** These rules keep it short enough to read and to use:
- **A paper becomes a foundation only if it adds an argument the principles rest on.** Every other source, including the Points of Significance columns, is cited in the requirements it supports.
- **Each point is made once.** A foundation's "What it asks of CurveBook" points to the requirements it supports (for example "→ `SP3.10`") rather than restating them.
- **Evidence lives in the sources file.** A requirement gives its rule, its strength, a short reason, and a source; the figures, worked examples, and locators behind it are in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).
- **A principle holds one idea.** When a principle gathers about ten requirements, check whether it holds two ideas and should be split.
- **The skeleton reads as a summary.** The principle statements and requirement titles alone should give the gist on one page, in about five minutes.
- **Per-method decisions go elsewhere.** Once a default is decided for a specific method (for example Welch's or Student's *t* test), it is recorded in a register of defaults (default, alternative, reason, source), not in this document's prose.

---

## 1. Vision

### 1.1 Why a statistics program needs a philosophy

Most statistics are done by people who are not statisticians, using general methods that someone else chose and tuned. In that sense statistics is partly a science of defaults (Gelman & Hennig, 2017, their §2.2). CurveBook supplies those defaults, so every default is a statistical decision made on the user's behalf.

Gelman and Hennig name the risk directly. Software that presents the default analysis as one click away tempts users with simplicity, and it also suggests that one correct method exists and that taking the user's choices away makes the result objective. It does not:
- even a one-click analysis depends on choices about how the data are coded and which values are excluded, and those choices can move *P* values and confidence intervals a long way;
- a method that needs no tuning still makes assumptions, and choosing a method *because* it needs no tuning is itself a decision (Gelman & Hennig, 2017, their §2.1, §2.2, and §6.2).

The Statistical Philosophy exists so that CurveBook's defaults are justified, visible, and open to criticism, rather than presented as the objective answer.

### 1.2 What CurveBook should be

CurveBook should give scientists results they can trust and the context to judge them.

- **Trustworthy.** Every number is right, and anyone can check that it is: methods cite their sources and are verified against independent implementations.
- **Honest about uncertainty.** Results lead with estimates and how precisely they are known, not with whether a threshold was crossed. Comparisons are reported directly, never inferred from significance or from overlapping error bars.
- **Transparent.** Every default has a stated reason, every result says what actually ran, and every change to the data (an exclusion, a transformation, a substituted test) is the user's visible, recorded act.
- **Respectful of the scientist's judgement.** CurveBook reports what it checked, explains what it found, and states what it could not check; the scientist decides. It never makes an analysis look objective by hiding the choices behind it, and it records choices neutrally, never implying that a choice was made in bad faith.
- **Modest.** One study is rarely definitive. Results are not presented as more conclusive than the data and the model allow, and the limits of an analysis are stated alongside its findings (Wasserstein et al., 2019).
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
| **V5 Awareness of multiple perspectives** | Different stakeholders hold different information and viewpoints. | Where reasonable methods disagree, CurveBook can show more than one (for example a *P* value alongside a Bayes factor) without presenting either as the objective answer. |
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

- Report the difference, not two significance levels; in a two-way design, the interaction or a contrast of differences → `SP2.1`.
- Lead with estimates and their uncertainty → `SP1.1`, `SP5.4`.
- Never infer a difference from a change in significance → `SP2.2`.
- Significance-derived displays (letter displays, brackets) carry the same risk → open question 5.

### 2.3 The garden of forking paths (Gelman & Loken, 2013)

#### The argument

Gelman and Loken show that an analysis can have a multiple-comparisons problem even when only one analysis is run. Every decision about which values to exclude, how to code a variable, which effect, interaction, or subgroup to report, and whether to combine groups could have gone differently had the data come out differently. No one needs to try test after test ("fishing"): each choice, made with the data in view, feels like the only reasonable one. But a *P* value describes what would happen under repeated samples analysed the same way, so when the analysis depends on the data, the nominal *P* value overstates the evidence.

They separate four procedures (their §1.2): a single test fixed in advance; a test chosen in advance from several; a single test whose details were chosen given the data; and fishing through many tests to report the best. Their claim is that much published work is the third kind, and that its researchers sincerely believe it is the first. They stress that this implies no cheating or bad faith (their §4.1).

Their remedy is not to forbid exploration, which they call good practice, but to be aware of the choices involved: analyse all relevant comparisons rather than the one that reached significance, separate exploratory from confirmatory analysis, and where possible follow an open-ended analysis with a pre-specified replication (their §4.3 and §4.4).

#### What it asks of CurveBook

- Never make a data-dependent choice on the user's behalf, such as picking the test from a normality test, or removing outliers and testing what is left → `SP3.4`, `SP4.2`, `SP4.3`; open questions 1 and 3.
- Record the user's choices rather than forbid them → `SP3.2`, `SP3.11`.
- Report every comparison in a family → `SP3.10`.
- Record choices neutrally, never implying misconduct → §1.2.
- Tell exploratory from pre-specified analyses → open question 10.

### 2.4 Beyond "*P* < 0.05" (Wasserstein, Schirm & Lazar, 2019)

#### The argument

This editorial introduced a special issue of *The American Statistician* on statistical inference. It begins with what not to do: do not base conclusions only on whether a result was "statistically significant", do not believe an effect exists because it was significant or is absent because it was not, do not read a *P* value as the probability that chance produced the result or that the hypothesis is true, and do not judge scientific or practical importance by significance (their §1).

The editors then go a step further than earlier guidance and recommend no longer using the term "statistically significant" at all, in words or as asterisks, and no longer splitting confidence intervals by whether they include the null value. *P* values themselves should stay, reported as continuous numbers and described in the context of the study (their §2). Their positive advice is summarised as "ATOM": accept uncertainty, and be thoughtful, open, and modest (their §3). Under "open" they quote Gelman and Hennig (2017) on the cost of pursuing only the appearance of objectivity.

They also argue that change must be gradual. Proposals that keep the familiar tools while adding better ones (for example, reporting a *P* value alongside an S-value, a Bayes factor bound, or a test against a minimal important effect) are more likely to be adopted than proposals that replace them outright (their §3.2.3 and §5).

**Status.** The editors present these ideas as their own distillation of the special issue, open to debate (their §1). The editorial is a strong voice in current methods literature, not a consensus position, so for CurveBook it informs virtue V2 rather than settling it.

#### What it asks of CurveBook

- Accept uncertainty; be thoughtful, open, and modest → §1.2.
- Add recommended methods beside familiar ones → open question 1.
- Show *P* values as numbers → `SP5.4`.
- Read an interval as a whole → `SP5.3`.
- Whether to say "significant" → open question 5.
- Complements to the *P* value, such as S-values and equivalence tests (both already in CurveBook) → virtue V5, deferred (§3).

---

## 3. Principles and requirements

Each principle (`SP1`, `SP2`, …) has a statement and a rationale tying it to the foundations. Under it, numbered requirements (`SP1.1`, …) are concrete and checkable, and cover only what CurveBook computes, reports, and chooses.
- **Strength.** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Coverage of the virtues.** Virtues V5 (multiple perspectives) and V7 (stability) have no principle yet. They are deferred on purpose: V7 has one requirement so far (`SP3.12`) and the wider question is open question 4, and V5 will be taken up when CurveBook's complements to the *P* value (for example S-values, equivalence tests, and Bayes factors) are discussed (§2.4).
- **Audit.** Requirements have not yet been audited against the code; known gaps are listed in [§6](#6-deviations).

### 3.1 SP1 Results show their uncertainty

**Statement.** Every result is presented as an estimate with error, never as an exact value.
**Rationale.** Virtues V1 and V4; Gelman and Stern (2006); Krzywinski and Altman (2013a).

- **SP1.1 Every estimate carries its uncertainty.** Each estimate a result reports (a mean, difference, slope, fitted parameter, or effect size) MUST appear with its uncertainty (a confidence interval or standard error) and the number of observations it rests on, in the result sheet and in generated text. Where no uncertainty can be computed, the result MUST say so rather than show the estimate alone (Krzywinski & Altman, 2013a; Gelman & Stern, 2006). *Check: planned audit of result tabs per analysis.*
- **SP1.2 Describing is not inferring.** Every spread quantity MUST be labelled as describing the data (SD, IQR, range) or as the precision of an estimate (SEM, confidence interval). Result labels and generated text MUST NOT use a bare "±" or "error" without naming which (Krzywinski & Altman, 2013a). Graphs follow the figure spec's rule that error bars say what they are (`F4.5`, draft PR #313). *Check: review.*
- **SP1.3 Shown precision matches known precision.** The default number of digits shown for an estimate SHOULD follow its uncertainty, so an estimate is not displayed as more exact than it is. Stored values, copies, and exports MUST keep full precision (`I6.10`). *Check: planned (`SPD1`); the rounding convention and its edge cases are open question 7.*
- **SP1.4 Small samples are flagged.** When an estimate's uncertainty rests on very few observations, the result SHOULD say so, because the uncertainty estimate itself is then unstable (Krzywinski & Altman, 2013b). *Check: planned; the threshold is open question 9.*

### 3.2 SP2 Comparisons are reported directly

**Statement.** When the question is whether results differ, CurveBook reports the difference itself.
**Rationale.** Gelman and Stern (2006); Krzywinski and Altman (2013b).

- **SP2.1 Report the comparison itself.** When the question is whether groups differ, the result MUST give the estimate of the difference with its confidence interval, and its *P* value where a test is run. How far error bars overlap MUST NOT be offered as evidence of a difference: whether two bars overlap says little about the *P* value (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). Graphs of the difference (for example, estimation plots) belong in the figure spec. *Check: review.*
- **SP2.2 Generated text never infers a difference indirectly.** Methods reports, checklist text, and other wording CurveBook generates MUST NOT conclude that groups differ because one comparison is significant and another is not, or because error bars do or do not overlap (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). *Check: review of `methods_report` wording.*
- **SP2.3 The comparison matches the design.** For paired or repeated measurements, the comparison reported MUST be the within-subject difference with its confidence interval, not a comparison computed as if the groups were independent, which ignores the pairing. Krzywinski and Altman (2013b) note that paired samples need their own kind of error bars; a source showing how much an unpaired comparison can hide is still needed. How pairs are drawn (for example, lines joining each pair) belongs in the figure spec. *Check: planned audit of paired analyses.*

### 3.3 SP3 Every choice is visible

**Statement.** Every choice that shapes a result is stated, recorded, and justified.
**Rationale.** Virtues V1 (transparency) and V3 (impartiality); Gelman and Hennig's warning against hiding decisions to appear objective (2017, their §2.1 and §6.2); Gelman and Loken (2013) on choices that depend on the data.

- **SP3.1 Results say what ran.** A result and its methods report MUST state the method that actually executed, including any fallback, approximation, and the settings used, not the method that was requested (virtue V1; `pitfalls.md` #10). *Check: review.*
- **SP3.2 Changes to the data are recorded acts.** Excluding a value, transforming data, or substituting one test for another MUST be a visible act of the user that the result and its methods report record, so the path from raw data to reported result can be retraced (virtue V1; Gelman & Hennig, 2017, their §6.2). *Check: review.*
- **SP3.3 Defaults state their reason.** Each statistical default (test, correction, interval type, error bar) SHOULD have a stated reason in CurveBook's documentation, including where a familiar default is kept against current recommendations (virtues V1 and V2; open question 1). *Check: review.*
- **SP3.4 CurveBook never chooses hypotheses from the data.** CurveBook MUST NOT derive a one-sided test's direction, or the comparisons a family of tests covers, from the observed data. Changing either after results are shown is a recorded change under `SP3.2` (virtue V3; `pitfalls.md` #10; Gelman & Loken, 2013). *Check: review.*
- **SP3.5 Say what cannot be checked.** Results SHOULD list the assumptions the data cannot test, such as independence of observations and random or representative sampling, as informational checklist items alongside the assumptions CurveBook does test (Krzywinski & Altman, 2013a, on sampling, and 2013c, on independence; virtue V6). *Check: planned per-analysis checklist tests (`SPD2`).*
- **SP3.6 The reference distribution is stated.** Where a result uses an approximation instead of the exact reference distribution (for example, a normal approximation in place of the *t* distribution), the result and its methods report MUST say so. The difference matters at small *n* (Krzywinski & Altman, 2013c). *Check: review.*
- **SP3.7 A *P* value carries its assumptions.** Each test result SHOULD name the assumptions its *P* value rests on (for example, normality and equal variances), so that "if the model's assumptions hold" has a stated meaning for that result (Krzywinski & Altman, 2013c). *Check: review.*
- **SP3.8 Missing data are counted.** A result MUST report how many observations it did not use and why, keeping values that were missing apart from values the user excluded, and stating how missing values were handled (for example, a whole subject dropped from a repeated-measures analysis, or kept in a mixed-effects model) (virtue V1). *Check: review.*
- **SP3.9 Multiplicity is stated.** A result that reports several comparisons MUST state the size of the family, the correction applied (or that none was), and whether each *P* value and interval is adjusted or unadjusted, whatever the default correction turns out to be (virtue V1; open question 6). *Check: review.*
- **SP3.10 Every comparison in a family is reported.** A result MUST report every comparison in the family it tested, whatever its *P* value; CurveBook MUST NOT offer a result view that lists only the comparisons that reached significance (Gelman & Loken, 2013). How graphs select comparisons to draw belongs in the figure spec; comparison brackets can hide non-significant comparisons today (`significant_only`, `hide_if_non_significant`, both off by default). *Check: review.*
- **SP3.11 Exclusions record their reason.** When a user excludes a value, CurveBook SHOULD let them record why (for example, a recording error, or a case outside the population studied), and the methods report SHOULD state the reasons, not only how many exclusions have one (Aguinis et al., 2013). *Check: review; excluded cells already take a reason and a note, and the methods report counts how many have one.*
- **SP3.12 Results are available with and without excluded values.** When values are excluded by hand or by an outlier rule, the result on all the data SHOULD be one step away, and the methods report SHOULD say whether the conclusion depends on the exclusion: outlier choices alone can change a study's conclusions (Aguinis et al., 2013; virtue V7). *Check: planned (`SPD4`).*

### 3.4 SP4 The scientist decides

**Statement.** CurveBook informs the scientist's judgement; it does not replace it.
**Rationale.** Virtue V6 (context dependence): CurveBook cannot know the scientist's aims, so it cannot choose for them.

- **SP4.1 Report, don't prescribe.** Assumption checks MUST report what was tested and what was found, and explain it; they MUST NOT recommend a replacement test, an exclusion, or a transformation (virtue V6; the diagnostics-only checklist, `R9.7`). Whether an explanation may say what a failed assumption does to *this* result is open question 2. *Check: review.*
- **SP4.2 Nothing changes on its own.** CurveBook MUST NOT switch test, exclude values, or transform data by itself on the basis of what the data show; every such change is the user's act (`SP3.2`) (virtues V3 and V6; Gelman & Hennig, 2017, their §2.1; Gelman & Loken, 2013). *Check: review.*
- **SP4.3 Guidance points to the design, not the data.** CurveBook's guidance on choosing a test SHOULD base the choice (for example, between a parametric and a nonparametric test) on the study design and on knowledge from outside the data, such as earlier studies, pilot data, or how the measurement is known to behave, and SHOULD NOT base it on a preliminary test of the same data. A preliminary normality test adds little: at large *n* the *t* test is robust to non-normality, and at small *n* the preliminary test has too little power to detect it (Rochon et al., 2012; Gelman & Loken, 2013). *Check: review of guides and checklist text.*

### 3.5 SP5 Results are explained for what they are

**Statement.** CurveBook's explanations say what each number means, and no more.
**Rationale.** Virtue V1(a): clear and unambiguous definitions of concepts.

- **SP5.1 *P* values are described correctly.** CurveBook's explanations MUST describe a *P* value as the probability of a result at least as extreme as the one observed if the null hypothesis and the model's assumptions hold. They MUST NOT describe it as the probability that the null hypothesis is true (Krzywinski & Altman, 2013c), or as the probability that chance alone produced the result (Wasserstein et al., 2019, their §1). *Check: review; the user guide already defines* P *values this way.*
- **SP5.2 Statistical significance is not importance.** CurveBook MUST NOT present a statistically significant result as important, or a non-significant one as unimportant or as evidence of no effect; importance is judged from the estimate and its interval (Gelman & Stern, 2006; Krzywinski & Altman, 2013c). Whether CurveBook's own text uses the word "significant" is open question 5. *Check: review.*
- **SP5.3 Intervals are described correctly.** CurveBook's own explanations (tooltips, guides, generated text) MUST state what a confidence interval means. A 95 % interval can be read as the set of values compatible with the data under the model: the values a test at the 0.05 level would not reject (Krzywinski & Altman, 2013c). Explanations MUST NOT suggest that an interval predicts where a replication's mean will fall: a 95 % interval captures the mean of a new sample less often than 95 % of the time (Krzywinski & Altman, 2013b). Explanations SHOULD discuss both ends of an interval rather than only whether it includes the null value, and SHOULD note that the interval is itself an estimate that depends on the model's assumptions (Wasserstein et al., 2019, their §3.3.2). *Check: review; the user guide already uses the compatibility reading.*
- **SP5.4 *P* values are shown as numbers.** A result MUST show each *P* value as a number (for example *P* = 0.08), never only as a threshold category such as "*P* < 0.05" or "ns"; where a value is too small to show at the chosen precision, it is shown as a bound (for example *P* < 0.0001) (Wasserstein et al., 2019, their §2; `I6.10`). *Check: review; exact* P *values are already the default.*
- **SP5.5 Assumption checks are described correctly.** An assumption check that finds no evidence of a violation MUST NOT be presented, in its wording or its status, as confirming the assumption: a sample is not normal because a normality test failed to reject, and the test only selects samples that look normal (Rochon et al., 2012). Explanations SHOULD note that such tests have little power at small *n* and flag trivial departures at large *n*. *Check: review (`SPD3`).*
- **SP5.6 Flagged points are candidates.** CurveBook's wording MUST present a point flagged by an outlier method as a candidate that may be an error, an accurate but unusual value, or an influential point, never as a confirmed bad value; only checking its source can tell which (Aguinis et al., 2013). *Check: review.*
- **SP5.7 Each outlier method says what it finds.** Each outlier method's explanation SHOULD state which kind of outlier it detects (for example, extreme values in one column, points far from a fitted curve, or points that move the estimates) and what it assumes, so that the method matches what the user means by an outlier (Aguinis et al., 2013). *Check: review.*

---

## 4. Where the rules live today

Until the Statistical Philosophy is adopted, these documents hold the binding rules. Each already serves one or more of the virtues above.

| Where | What it says | Virtues |
|---|---|---|
| [`AGENTS.md`](../AGENTS.md#1-hard-rules-must) `D1` | How statistics code is checked: every routine cites a source, defines its edge cases, and is tested against an independent oracle. This is about getting results right, not about which analyses to offer or how to present them. | V2, V3, V4 |
| [`statistics-implementation.md`](implementation/statistics-implementation.md) | The developer guide for `crates/math` and `crates/stats`: which methods exist and what they cite. [Section 6](implementation/statistics-implementation.md#6-plain-language-analysis-checklists--verification-standard) holds the one real policy statement, a diagnostics-only checklist (`R9.7`). Each result reports its assumption checks, but never recommends switching tests, excluding data, or transforming. | V1, V4, V6 |
| [`pitfalls.md` #10](pitfalls.md#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) | The methods report describes the method that actually ran, including any fallback. One-sided tests use a direction chosen in advance, never the direction the data happened to show. | V1, V3 |
| [`interface-design.md` I6.10](interface-design.md#6-micro-copy-and-labels) and [`file-formats.md`](file-formats.md) (`show_significance_stars`) | Exact *P* values by default; significance stars are opt-in. | Gelman & Stern |
| [`interpreting-results.md`](reference/interpreting-results.md) | The user-facing guide: *P* values, confidence intervals, S-values, and equivalence testing (TOST) instead of reading a large *P* value as "no difference". | V1, Gelman & Stern |
| [`verification.html`](verification.html) | The public page on how results are checked (NIST benchmarks, R oracles). | V1, V3 |

---

## 5. Open questions

These need a decision before the Statistical Philosophy becomes a reference.

1. **Familiar or recommended defaults (V2 against V1 and V3).** Examples: Student's or Welch's *t* test as the unpaired default; ordinary or Welch's ANOVA; whether normality tests are offered as a step that picks the test, which Gelman and Loken's argument (§2.3) counts against. Rochon et al. (2012) found that a normality pretest distorts the error rate of the *t* test run on the samples that pass it, while the two-stage procedure as a whole gains little: the pretest is less dangerous than unnecessary. Choosing between pooled and Welch's *t* from a variance pretest is reported to fail in the same way (Zimmerman, cited by Rochon et al.; not yet read). Recommended methods are more likely to be adopted when they sit beside familiar ones (Wasserstein et al., 2019, their §5).
2. **Reporting or guiding (V6 against V1).** Whether a checklist item may say what a failed assumption does to *this* result (for example "the *P* value may be too small") without naming a replacement test.
3. **Outlier tools (V1 and V7).** Whether outlier methods only flag points, with removal always a separate, visible, recorded act that the methods report states. Removing points and then testing what is left is a choice that depends on the data (Gelman & Loken, 2013). Aguinis et al. (2013) support flagging only: detection yields candidates, a point is removed only once its cause is established as an error, and results affected by influential points are reported with and without them (→ `SP3.11`, `SP3.12`, `SP5.6`).
4. **Stability (V7).** Whether and how CurveBook shows a result under reasonable alternative choices.
5. **Significance-derived displays (Gelman & Stern).** How compact letter displays and significance brackets are offered and labelled (a letter display groups means by pairwise significance, so two means can share no letter while neither differs significantly from a third), and whether CurveBook's own text ever uses the word "significant". Wasserstein et al. (2019) recommend dropping the term entirely, asterisks included, but that is one position rather than a consensus (§2.4). A middle position: CurveBook's own generated text never says "significant", while stars, letter displays, and brackets stay available, opt-in, and labelled.
6. **Multiplicity.** Whether a family of comparisons is corrected by default, which correction is the default, and why.
7. **Rounding convention for `SP1.3`.** How many digits an estimate shows given its uncertainty (for example, rounding the estimate to the decimal place of the uncertainty's second significant digit), and which source the convention rests on. Two edge cases need an answer: rows in one result table whose uncertainties differ widely, which would otherwise show different numbers of digits and be hard to scan down a column; and estimates whose uncertainty is not a number, infinite, or cannot be estimated (for example, an ambiguous nonlinear fit), which need a fallback.
8. **Default error bar.** Which uncertainty a mean is shown with by default; how bars are drawn and labelled belongs in the figure spec. Today graphs default to SD bars (`ErrorBarMetric::Sd` in `crates/doc/src/graph.rs`). SD bars describe how spread out the data are, but individual points are drawn by default, so they partly repeat what the points show. SEM bars are the shortest, and a common belief about what their overlap says about significance is wrong. 95 % confidence-interval bars show how precisely each mean is known, which matches `SP1.1` (Krzywinski & Altman, 2013b). This is an instance of open question 1.
9. **Small-sample threshold for `SP1.4`.** Below what *n* a result flags its uncertainty estimate as unstable, and which source the threshold rests on.
10. **Pre-specified and exploratory analyses (Gelman & Loken).** Whether CurveBook lets a user mark an analysis as specified before the data were seen, and whether the methods report then says which analyses were pre-specified and which exploratory.

---

## 6. Deviations

Known gaps between a requirement and the code, one line each, to be specified when the work is planned.

| ID | Requirement | Gap |
|---|---|---|
| `SPD1` | SP1.3 | Digits shown are a fixed per-analysis setting, not derived from each estimate's uncertainty. |
| `SPD2` | SP3.5 | No analysis's checklist states independence of observations or the sampling assumption, apart from a note on AUC standard errors. |
| `SPD3` | SP5.5 | Normality checks for two groups, paired differences, and regression residuals show a `Pass` status when the test does not reject, although their text correctly says that a large *P* value does not prove normality (`crates/stats/src/two_group/sheet.rs`, `crates/stats/src/regression.rs`). |
| `SPD4` | SP3.12 | Nonlinear regression's ROUT `Eliminate` option excludes flagged points and refits; the methods report says so, but no output was found showing the fit with all points for comparison (`crates/fit/src/result.rs`; not fully checked while curve fitting is pinned). |

---

## References

- **Aguinis, H., Gottfredson, R. K. & Joo, H. (2013).** Best-practice recommendations for defining, identifying, and handling outliers. *Organizational Research Methods* **16**(2), 270–301. <https://doi.org/10.1177/1094428112470848>
- **Gelman, A. & Hennig, C. (2017).** Beyond subjective and objective in statistics (with discussion). *Journal of the Royal Statistical Society: Series A (Statistics in Society)* **180**(4), 967–1033. <https://doi.org/10.1111/rssa.12276>
- **Gelman, A. & Stern, H. (2006).** The difference between "significant" and "not significant" is not itself statistically significant. *The American Statistician* **60**(4), 328–331. <https://doi.org/10.1198/000313006X152649>
- **Gelman, A. & Loken, E. (2013).** The garden of forking paths: Why multiple comparisons can be a problem, even when there is no "fishing expedition" or "p-hacking" and the research hypothesis was posited ahead of time. Unpublished manuscript, Department of Statistics, Columbia University, 14 November 2013. A shorter version was published as: Gelman, A. & Loken, E. (2014). The statistical crisis in science. *American Scientist* **102**(6), 460. <https://doi.org/10.1511/2014.111.460>
- **Krzywinski, M. & Altman, N. (2013a).** Importance of being uncertain. *Nature Methods* **10**(9), 809–810. <https://doi.org/10.1038/nmeth.2613>
- **Krzywinski, M. & Altman, N. (2013b).** Error bars. *Nature Methods* **10**(10), 921–922. <https://doi.org/10.1038/nmeth.2659>
- **Krzywinski, M. & Altman, N. (2013c).** Significance, *P* values and *t*-tests. *Nature Methods* **10**(11), 1041–1042. <https://doi.org/10.1038/nmeth.2698>
- **Rochon, J., Gondan, M. & Kieser, M. (2012).** To test or not to test: Preliminary assessment of normality when comparing two independent samples. *BMC Medical Research Methodology* **12**, 81. <https://doi.org/10.1186/1471-2288-12-81>
- **Wasserstein, R. L., Schirm, A. L. & Lazar, N. A. (2019).** Moving to a world beyond "*p* < 0.05". *The American Statistician* **73**(sup1), 1–19. <https://doi.org/10.1080/00031305.2019.1583913>
