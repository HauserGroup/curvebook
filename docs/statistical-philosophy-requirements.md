# Statistical Philosophy: requirements (working notes)

> **Agents and contributors: do not reference this file.** Like the [Statistical Philosophy](statistical-philosophy.md) itself, these are a maintainer's working notes, not policy.

These are the concrete, checkable requirements under each principle of the [Statistical Philosophy](statistical-philosophy.md), which holds the vision, the foundations, the principles' rationales, the open questions, and the references. They cover only what CurveBook computes, reports, and chooses.
- **Strength.** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Citations.** Author–year citations refer to the Statistical Philosophy's [references](statistical-philosophy.md#references); the passage each rests on is in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md). Open questions are numbered as in the Statistical Philosophy's [§5](statistical-philosophy.md#5-open-questions).
- **Audit.** Requirements have not yet been audited against the code; known gaps are listed under [Deviations](#deviations).

---

## SP1 Results show their uncertainty

Statement and rationale: [Statistical Philosophy §3.1](statistical-philosophy.md#31-sp1-results-show-their-uncertainty).

- **SP1.1 Every estimate carries its uncertainty.** Each estimate a result reports (a mean, difference, slope, fitted parameter, or effect size) MUST appear with its uncertainty (a confidence interval or standard error) and the number of observations it rests on, in the result sheet and in generated text. Where no uncertainty can be computed, the result MUST say so rather than show the estimate alone (Krzywinski & Altman, 2013a; Gelman & Stern, 2006). *Check: planned audit of result tabs per analysis.*
- **SP1.2 Describing is not inferring.** Every spread quantity MUST be labelled as describing the data (SD, IQR, range) or as the precision of an estimate (SEM, confidence interval). Result labels and generated text MUST NOT use a bare "±" or "error" without naming which (Krzywinski & Altman, 2013a). Graphs follow the figure spec's rule that error bars say what they are (`F4.5`, draft PR #313). *Check: review.*
- **SP1.3 Shown precision matches known precision.** The default number of digits shown for an estimate SHOULD follow its uncertainty, so an estimate is not displayed as more exact than it is. Stored values, copies, and exports MUST keep full precision (`I6.10`). *Check: planned (`SPD1`); the rounding convention and its edge cases are open question 7.*
- **SP1.4 Small samples are flagged.** When an estimate's uncertainty rests on very few observations, the result SHOULD say so, because the uncertainty estimate itself is then unstable (Krzywinski & Altman, 2013b). *Check: planned; the threshold is open question 9.*

## SP2 Comparisons are reported directly

Statement and rationale: [Statistical Philosophy §3.2](statistical-philosophy.md#32-sp2-comparisons-are-reported-directly).

- **SP2.1 Report the comparison itself.** When the question is whether groups differ, the result MUST give the estimate of the difference with its confidence interval, and its *P* value where a test is run. How far error bars overlap MUST NOT be offered as evidence of a difference: whether two bars overlap says little about the *P* value (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). Graphs of the difference (for example, estimation plots) belong in the figure spec. *Check: review.*
- **SP2.2 Generated text never infers a difference indirectly.** Methods reports, checklist text, and other wording CurveBook generates MUST NOT conclude that groups differ because one comparison is significant and another is not, or because error bars do or do not overlap (Gelman & Stern, 2006; Krzywinski & Altman, 2013b). *Check: review of `methods_report` wording.*
- **SP2.3 The comparison matches the design.** For paired or repeated measurements, the comparison reported MUST be the within-subject difference with its confidence interval, not a comparison computed as if the groups were independent, which ignores the pairing. Krzywinski and Altman (2013b) note that paired samples need their own kind of error bars; a source showing how much an unpaired comparison can hide is still needed. How pairs are drawn (for example, lines joining each pair) belongs in the figure spec. *Check: planned audit of paired analyses.*

## SP3 Every choice is visible

Statement and rationale: [Statistical Philosophy §3.3](statistical-philosophy.md#33-sp3-every-choice-is-visible).

- **SP3.1 Results say what ran.** A result and its methods report MUST state the method that actually executed, including any fallback, approximation, and the settings used, not the method that was requested (virtue V1; `pitfalls.md` #10). *Check: review.*
- **SP3.2 Defaults state their reason.** Each statistical default (test, correction, interval type, error bar) SHOULD have a stated reason in CurveBook's documentation, including where a familiar default is kept against current recommendations (virtues V1 and V2; open question 1). *Check: review.*
- **SP3.3 CurveBook never chooses hypotheses from the data.** CurveBook MUST NOT derive a one-sided test's direction, the comparisons a family of tests covers, or the significance level from the observed data. Changing any of them after results are shown is a recorded change under `SP6.1` (virtue V3; `pitfalls.md` #10; Gelman & Loken, 2013; Gigerenzer, 2018). *Check: review.*
- **SP3.4 Say what cannot be checked.** Results SHOULD list the assumptions the data cannot test, such as independence of observations and random or representative sampling, as informational checklist items alongside the assumptions CurveBook does test (Krzywinski & Altman, 2013a, on sampling, and 2013c, on independence; Gigerenzer, 2018; virtue V6). *Check: planned per-analysis checklist tests (`SPD2`).*
- **SP3.5 The reference distribution is stated.** Where a result uses an approximation instead of the exact reference distribution (for example, a normal approximation in place of the *t* distribution), the result and its methods report MUST say so. The difference matters at small *n* (Krzywinski & Altman, 2013c). *Check: review.*
- **SP3.6 A *P* value carries its assumptions.** Each test result SHOULD name the assumptions its *P* value rests on (for example, normality and equal variances), so that "if the model's assumptions hold" has a stated meaning for that result (Krzywinski & Altman, 2013c; Gigerenzer, 2018). *Check: review.*
- **SP3.7 Multiplicity is stated.** A result that reports several comparisons MUST state the size of the family, the correction applied (or that none was), and whether each *P* value and interval is adjusted or unadjusted, whatever the default correction turns out to be (virtue V1; open question 6). *Check: review.*
- **SP3.8 Every comparison in a family is reported.** A result MUST report every comparison in the family it tested, whatever its *P* value; CurveBook MUST NOT offer a result view that lists only the comparisons that reached significance (Gelman & Loken, 2013). How graphs select comparisons to draw belongs in the figure spec; comparison brackets can hide non-significant comparisons today (`significant_only`, `hide_if_non_significant`, both off by default). *Check: review.*

## SP4 The scientist decides

Statement and rationale: [Statistical Philosophy §3.4](statistical-philosophy.md#34-sp4-the-scientist-decides).

- **SP4.1 Report, don't prescribe.** Assumption checks MUST report what was tested and what was found, and explain it; they MUST NOT recommend a replacement test, an exclusion, or a transformation (virtue V6; the diagnostics-only checklist, `R9.7`). Whether an explanation may say what a failed assumption does to *this* result is open question 2. *Check: review.*
- **SP4.2 Nothing changes on its own.** CurveBook MUST NOT switch test, exclude values, or transform data by itself on the basis of what the data show; every such change is the user's act (`SP6.1`) (virtues V3 and V6; Gelman & Hennig, 2017, their §2.1; Gelman & Loken, 2013). *Check: review.*
- **SP4.3 Guidance points to the design, not the data.** CurveBook's guidance on choosing a test SHOULD base the choice (for example, between a parametric and a nonparametric test) on the study design and on knowledge from outside the data, such as earlier studies, pilot data, or how the measurement is known to behave, and SHOULD NOT base it on a preliminary test of the same data. A preliminary normality test adds little: at large *n* the *t* test is robust to non-normality, and at small *n* the preliminary test has too little power to detect it (Rochon et al., 2012; Gelman & Loken, 2013; Gigerenzer, 2018). *Check: review of guides and checklist text.*

## SP5 Results are explained for what they are

Statement and rationale: [Statistical Philosophy §3.5](statistical-philosophy.md#35-sp5-results-are-explained-for-what-they-are).

- **SP5.1 *P* values are described correctly.** CurveBook's explanations MUST describe a *P* value as the probability of a result at least as extreme as the one observed if the null hypothesis and the model's assumptions hold. They MUST NOT describe it as the probability that the null hypothesis is true (Krzywinski & Altman, 2013c), as the probability that chance alone produced the result (Wasserstein et al., 2019, their §1), or 1 − *P* as the probability that a replication will succeed (Gigerenzer, 2018). *Check: review; the user guide already defines* P *values this way.*
- **SP5.2 Statistical significance is not importance.** CurveBook MUST NOT present a statistically significant result as important or as proof that an effect exists, or a non-significant one as unimportant or as evidence of no effect; importance is judged from the estimate and its interval (Gelman & Stern, 2006; Krzywinski & Altman, 2013c; Gigerenzer, 2018). Whether CurveBook's own text uses the word "significant" is open question 5. *Check: review.*
- **SP5.3 Intervals are described correctly.** CurveBook's own explanations (tooltips, guides, generated text) MUST state what a confidence interval means. A 95 % interval can be read as the set of values compatible with the data under the model: the values a test at the 0.05 level would not reject (Krzywinski & Altman, 2013c). Explanations MUST NOT say that a computed 95 % interval has a 95 % chance of containing the true value: it either contains it or not, and the 95 % describes how often intervals from many valid studies would (Greenland et al., 2016). Nor may they suggest that an interval predicts where a replication's mean will fall: a 95 % interval captures the mean of a new sample less often than 95 % of the time (Krzywinski & Altman, 2013b). Explanations SHOULD discuss both ends of an interval rather than only whether it includes the null value, and SHOULD note that the interval is itself an estimate that depends on the model's assumptions (Wasserstein et al., 2019, their §3.3.2). *Check: review; the user guide already uses the compatibility reading.*
- **SP5.4 *P* values are shown as numbers.** A result MUST show each *P* value as a number (for example *P* = 0.08), never only as a threshold category such as "*P* < 0.05" or "ns"; where a value is too small to show at the chosen precision, it is shown as a bound (for example *P* < 0.0001) (Wasserstein et al., 2019, their §2; Gigerenzer, 2018; `I6.10`). Exact values also keep a *P* value from being confused with the significance level. *Check: review; exact* P *values are already the default.*
- **SP5.5 Assumption checks are described correctly.** An assumption check that finds no evidence of a violation MUST NOT be presented, in its wording or its status, as confirming the assumption: a sample is not normal because a normality test failed to reject, and the test only selects samples that look normal (Rochon et al., 2012). Explanations SHOULD note that such tests have little power at small *n* and flag trivial departures at large *n*. *Check: review (`SPD3`).*
- **SP5.6 Flagged points are candidates.** CurveBook's wording MUST present a point flagged by an outlier method as a candidate that may be an error, an accurate but unusual value, or an influential point, never as a confirmed bad value; only checking its source can tell which (Aguinis et al., 2013). *Check: review.*
- **SP5.7 Each outlier method says what it finds.** Each outlier method's explanation SHOULD state which kind of outlier it detects (for example, extreme values in one column, points far from a fitted curve, or points that move the estimates) and what it assumes, so that the method matches what the user means by an outlier (Aguinis et al., 2013). *Check: review.*
- **SP5.8 Power describes a design, not a result.** CurveBook MUST NOT compute power from a result's observed effect, and MUST NOT present high power as a reason to read a non-significant result as support for the null hypothesis. Power calculated from the observed data is a transformation of the *P* value and says nothing more about the alternatives; power is offered for planning a study (Greenland et al., 2016). Nor may CurveBook present a detectable effect, or the power at a chosen effect size, computed after a non-significant result, as a bound on the true effect: the study closer to significance would then seem to support the null hypothesis more strongly (Hoenig & Heisey, 2001). The power tools' explanations SHOULD say that they are for planning a study, and that a finished study is read from its confidence interval, or from an equivalence test where the question is whether an effect is negligible. *Check: review of the power tools' text, including the "Detectable Effect" result; the tools are prospective only today, but do not yet say so.*

## SP6 The data's path can be retraced

Statement and rationale: [Statistical Philosophy §3.6](statistical-philosophy.md#36-sp6-the-datas-path-can-be-retraced).

- **SP6.1 Changes to the data are recorded acts.** Excluding a value, transforming data, or substituting one test for another MUST be a visible act of the user that the result and its methods report record, so the path from raw data to reported result can be retraced (virtue V1; Gelman & Hennig, 2017, their §6.2). *Check: review.*
- **SP6.2 Missing data are counted.** A result MUST report how many observations it did not use and why, keeping values that were missing apart from values the user excluded, and stating how missing values were handled (for example, a whole subject dropped from a repeated-measures analysis, or kept in a mixed-effects model) (virtue V1). *Check: review.*
- **SP6.3 Exclusions record their reason.** When a user excludes a value, CurveBook SHOULD let them record why (for example, a recording error, or a case outside the population studied), and the methods report SHOULD state the reasons, not only how many exclusions have one (Aguinis et al., 2013). *Check: review; excluded cells already take a reason and a note, and the methods report counts how many have one.*
- **SP6.4 Results are available with and without excluded values.** When values are excluded by hand or by an outlier rule, the result on all the data SHOULD be one step away, and the methods report SHOULD say whether the conclusion depends on the exclusion: outlier choices alone can change a study's conclusions (Aguinis et al., 2013; virtue V7). *Check: planned (`SPD4`).*

---

## Deviations

Known gaps between a requirement and the code, one line each, to be specified when the work is planned.

| ID | Requirement | Gap |
|---|---|---|
| `SPD1` | SP1.3 | Digits shown are a fixed per-analysis setting, not derived from each estimate's uncertainty. |
| `SPD2` | SP3.4 | No analysis's checklist states independence of observations or the sampling assumption, apart from a note on AUC standard errors. |
| `SPD3` | SP5.5 | Normality checks for two groups, paired differences, and regression residuals show a `Pass` status when the test does not reject, although their text correctly says that a large *P* value does not prove normality (`crates/stats/src/two_group/sheet.rs`, `crates/stats/src/regression.rs`). |
| `SPD4` | SP6.4 | Nonlinear regression's ROUT `Eliminate` option excludes flagged points and refits; the methods report says so, but no output was found showing the fit with all points for comparison (`crates/fit/src/result.rs`; not fully checked while curve fitting is pinned). |
