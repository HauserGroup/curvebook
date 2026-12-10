# CurveBook Statistical Philosophy (working notes)

> **Agents and contributors: do not reference this file.** The Statistical Philosophy is a maintainer's working notes, not policy, and it is not a reference for anything yet. Do not cite, link to, or follow anything here as a rule, and do not treat anything missing from it as a decision. The binding rules are in the documents listed in [§4](#4-where-the-rules-live-today); cite those instead.

The Statistical Philosophy sets out how CurveBook should handle statistics: which analyses it offers, how it presents results, and how it chooses defaults. It describes the target, not the current state, and it has three levels:
1. **Philosophy:** what CurveBook should be, and the foundations that justify it (§1–2).
2. **Principles:** what follows from the philosophy (§3, `SP1`, `SP2`, …).
3. **Requirements:** concrete, checkable points under each principle (`SP1.1`, …), kept in [`statistical-philosophy-requirements.md`](statistical-philosophy-requirements.md), together with the known deviations from them.

How requirements are implemented belongs in the roadmap. How results are drawn belongs in the figure spec, and how the interface behaves belongs in [`interface-design.md`](interface-design.md).

**Ideas beyond statistics.** A paper can suggest something worth adding to CurveBook even when it is not a statistical principle or requirement: a kind of figure, an interface behaviour, a new analysis, or a better workflow. Such an idea is not dropped because it falls outside these files. The triage reports it to the maintainer, who decides whether and where it goes (the roadmap, the figure spec, or `interface-design.md`). Until the maintainer places an idea, it is listed under [Ideas reported](statistical-philosophy-sources.md#ideas-reported) in the sources file, so it is not lost.

**How this document is written.** The Statistical Philosophy is three files, and each kind of content lives in exactly one of them:

| File | Holds |
|---|---|
| This file | Vision, foundations, practices CurveBook should make harder, principles (statement and rationale), open questions, references |
| [`statistical-philosophy-requirements.md`](statistical-philosophy-requirements.md) | Requirements (title, rule, strength, check) and the deviations from them |
| [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md) | For each source: the version read, and the passage, figure, or table each item rests on; ideas reported but not yet placed |

Other files refer to an item only by its ID (`SP1`, `SP1.1`, `SPD1`, `SPA1`) or open-question number, never by restating it. These rules keep the files short:
- **Triage each paper.** Every triage begins with a summary of the paper in two or three sentences, whatever the verdict. A paper may then (0) add nothing new, which is always an acceptable verdict: it is then only listed as read in the sources file's table of versions read, so it is not read again. Otherwise, in order of preference, it (1) strengthens an existing requirement, open question, or practice in §2.5, adding only a citation there; (2) adds a requirement, if it brings a new, checkable rule that no existing requirement can be widened to cover, or adds a practice to §2.5 that no listed practice covers; (3) belongs elsewhere: drawing in the figure spec, interface behaviour in `interface-design.md`, a per-method default in the register of defaults; if that document does not exist yet, record no rows, and let the versions-read note name the pages to return to; or (4) becomes a foundation, only if it adds an argument the principles rest on.
- **Nothing is added without the maintainer.** An agent triaging a paper reports its summary, proposed verdict, and the exact edits it would make, then waits: it changes none of the three files until the maintainer approves those edits. This holds for every verdict, including (0).
- **Sources first.** Record the passage in the sources file before writing the requirement or open question it supports. Cite only sources listed as read: a work known only through another source's citation is not cited.
- **Open questions hold the question, not the argument.** Each states the decision, the options, and at most three citations; the arguments stay in the sources file's rows.
- **Evidence stays in the sources file.** A requirement gives its rule, its strength, a short reason, and a source; figures and worked examples stay with their locators.
- **A principle holds one idea.** When a principle gathers about ten requirements, check whether it holds two ideas and should be split.
- **IDs are never reused.** A retired requirement keeps its number, marked as retired, so references elsewhere fail visibly rather than silently pointing at something else.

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

Gelman and Hennig list common problems in published work (their §6.2). Several are things software can make easier or harder; they open CurveBook's list of practices to make harder (§2.5, `SPA1`–`SPA5`).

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

Authors who otherwise favour correcting for multiplicity make the same point: a correction cannot make the result of a data-driven analysis confirmatory (Bender & Lange, 2001).

#### What it asks of CurveBook

- Never make a data-dependent choice on the user's behalf, such as picking the test from a normality test, or removing outliers and testing what is left → `SP3.3`, `SP4.2`, `SP4.3`; open questions 1 and 3.
- Record the user's choices rather than forbid them → `SP6.1`, `SP6.3`.
- Report every comparison in a family → `SP3.8`.
- Record choices neutrally, never implying misconduct → §1.2.
- Tell exploratory from pre-specified analyses → open question 10.

### 2.4 Beyond "*P* < 0.05" (Wasserstein, Schirm & Lazar, 2019)

#### The argument

This editorial introduced a special issue of *The American Statistician* on statistical inference. It begins with what not to do: do not base conclusions only on whether a result was "statistically significant", do not believe an effect exists because it was significant or is absent because it was not, do not read a *P* value as the probability that chance produced the result or that the hypothesis is true, and do not judge scientific or practical importance by significance (their §1).

The editors then go a step further than earlier guidance and recommend no longer using the term "statistically significant" at all, in words or as asterisks, and no longer splitting confidence intervals by whether they include the null value. *P* values themselves should stay, reported as continuous numbers and described in the context of the study (their §2). Their positive advice is summarised as "ATOM": accept uncertainty, and be thoughtful, open, and modest (their §3). Under "open" they quote Gelman and Hennig (2017) on the cost of pursuing only the appearance of objectivity.

They also argue that change must be gradual. Proposals that keep the familiar tools while adding better ones (for example, reporting a *P* value alongside an S-value, a Bayes factor bound, or a test against a minimal important effect) are more likely to be adopted than proposals that replace them outright (their §3.2.3 and §5).

**Status.** The editors present these ideas as their own distillation of the special issue, open to debate (their §1). The editorial is a strong voice in current methods literature, not a consensus position, so for CurveBook it informs virtue V2 rather than settling it. A task force appointed by the ASA's president answered it two years later: the editorial is not ASA policy, and *P* values and significance tests, properly applied and interpreted, should not be abandoned (Benjamini et al., 2021).

#### What it asks of CurveBook

- Accept uncertainty; be thoughtful, open, and modest → §1.2.
- Add recommended methods beside familiar ones → open question 1.
- Show *P* values as numbers → `SP5.4`.
- Read an interval as a whole → `SP5.3`.
- Whether to say "significant" → open question 5.
- Complements to the *P* value, such as S-values and equivalence tests (both already in CurveBook) → virtue V5, deferred (§3).

### 2.5 Practices CurveBook should make harder

The papers behind these foundations describe practices that weaken published results. Some happen in software, so software can make them easier or harder; others happen before the data reach CurveBook, where it can at most say what it cannot see. Each entry names the practice, at most three sources, and how CurveBook makes it harder: by a requirement, by an open question, or by stating that the practice is outside its view. Entries describe practices, not motives (§1.2).

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA1` | Presenting an analysis that depended on the data without saying that exploration and selection took place | Gelman & Hennig (2017); Gelman & Loken (2013) | Choices are recorded (`SP6.1`) and every comparison in a family is reported (`SP3.8`); marking analyses as pre-specified is open question 10 |
| `SPA2` | Choosing a method because it needs no tuning, so that it seems objective | Gelman & Hennig (2017) | Defaults state their reason (`SP3.2`) |
| `SPA3` | Choosing a method because it "makes no assumptions", when every method, nonparametric ones included, assumes something | Gelman & Hennig (2017); Delacre et al. (2017) | Each *P* value names its assumptions, rank tests included (`SP3.6`) |
| `SPA4` | Using a standard method without considering whether it suits the situation | Gelman & Hennig (2017) | Results list what the data cannot check (`SP3.4`); guidance points to the design (`SP4.3`) |
| `SPA5` | Departing from a standard method without saying why | Gelman & Hennig (2017) | Results say what ran (`SP3.1`); defaults state their reason (`SP3.2`) |
| `SPA6` | Counting replicates (wells, aliquots, repeated readings) as independent samples | Cumming et al. (2007); Vaux (2012); Krzywinski & Altman (2014d) | In a nested table CurveBook knows which values are technical replicates, and its nested tests use the units as *n*; elsewhere it cannot tell, and results state the assumption (`SP3.4`) |
| `SPA7` | Showing error bars or *P* values for a single "representative" experiment | Cumming et al. (2007); Vaux (2012); Lord et al. (2020) | Outside CurveBook's view; how such figures are drawn belongs in the figure spec |
| `SPA8` | Repeating an experiment until *P* < 0.05 | Vaux (2012) | Outside CurveBook's view; open question 10 |
| `SPA9` | Summarising small groups as bars of mean ± SEM, which hides the data and makes groups look more different | Cumming et al. (2007); Weissgerber et al. (2015) | Points are drawn by default; the default bar is open question 8 |
| `SPA10` | Inferring a difference from overlapping error bars, or from one significant and one non-significant result | Gelman & Stern (2006); Krzywinski & Altman (2013b); Cumming et al. (2007) | `SP2.1`, `SP2.2` |
| `SPA11` | Analysing paired, repeated, or blocked measurements as independent groups | Krzywinski & Altman (2014a, 2014d); Weissgerber et al. (2015) | `SP2.3` |
| `SPA12` | Choosing the test from a preliminary test of the same data | Rochon et al. (2012); Delacre et al. (2017); Gelman & Loken (2013) | `SP4.2`, `SP4.3`; known gap `SPD5` |
| `SPA13` | Removing outlying points before establishing that they are errors, then testing what is left | Aguinis et al. (2013); Gelman & Loken (2013) | `SP4.2`, `SP6.3`, `SP6.4`; open question 3 |
| `SPA14` | Reporting only the comparisons that reached significance | Gelman & Loken (2013); Benjamini et al. (2021) | `SP3.8` |
| `SPA15` | Reading a non-significant result as evidence of no effect, including through power computed afterwards | Gigerenzer (2018); Hoenig & Heisey (2001); Greenland et al. (2016) | `SP5.2`, `SP5.8` |
| `SPA16` | Taking a significant estimate from a small study at face value, or using it as the effect size to plan the next study | Gelman & Carlin (2014) | `SP1.4`, `SP5.8` |
| `SPA17` | Judging an effect by a "small", "medium", or "large" label for its standardized size, or comparing standardized effects across designs or populations as if they shared one scale | Baguley (2009) | `SP5.10` |

---

## 3. Principles

Each principle (`SP1`, `SP2`, …) has a statement and a rationale tying it to the foundations. Its requirements, with their strength and checks, are in [`statistical-philosophy-requirements.md`](statistical-philosophy-requirements.md).
- **Coverage of the virtues.** Virtues V5 (multiple perspectives) and V7 (stability) have no principle yet. They are deferred on purpose: V7 has one requirement so far (`SP6.4`) and the wider question is open question 4, and V5 will be taken up when CurveBook's complements to the *P* value (for example S-values, equivalence tests, and Bayes factors) are discussed (§2.4).

### 3.1 SP1 Results show their uncertainty

**Statement.** Every result is presented as an estimate with error, never as an exact value.
**Rationale.** Virtues V1 and V4; Gelman and Stern (2006); Krzywinski and Altman (2013a).

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp1-results-show-their-uncertainty).

### 3.2 SP2 Comparisons are reported directly

**Statement.** When the question is whether results differ, CurveBook reports the difference itself.
**Rationale.** Gelman and Stern (2006); Krzywinski and Altman (2013b).

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp2-comparisons-are-reported-directly).

### 3.3 SP3 Every choice is visible

**Statement.** Every choice that shapes a result is stated and justified.
**Rationale.** Virtues V1 (transparency) and V3 (impartiality); Gelman and Hennig's warning against hiding decisions to appear objective (2017, their §2.1 and §6.2); Gelman and Loken (2013) on choices that depend on the data.

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp3-every-choice-is-visible).

### 3.4 SP4 The scientist decides

**Statement.** CurveBook informs the scientist's judgement; it does not replace it.
**Rationale.** Virtue V6 (context dependence): CurveBook cannot know the scientist's aims, so it cannot choose for them.

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp4-the-scientist-decides).

### 3.5 SP5 Results are explained for what they are

**Statement.** CurveBook's explanations say what each number means, and no more.
**Rationale.** Virtue V1(a): clear and unambiguous definitions of concepts.

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp5-results-are-explained-for-what-they-are).

### 3.6 SP6 The data's path can be retraced

**Statement.** Anyone can follow a result back to the raw data: every value left out and every change made is counted, recorded, and explained.
**Rationale.** Virtues V1 (transparency) and V7 (stability); Gelman and Hennig's list of undisclosed data-dependent choices (2017, their §6.2); Aguinis et al. (2013) on outlier handling.

Requirements: [in the requirements file](statistical-philosophy-requirements.md#sp6-the-datas-path-can-be-retraced).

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

These need a decision before the Statistical Philosophy becomes a reference. Each states the decision and the options; the arguments are in the sources file's rows.

1. **Familiar or recommended defaults (V2 against V1 and V3).** Where familiar practice and current recommendations differ, which one a default follows, or whether both are shown. Examples: Student's or Welch's *t* test (Student's today); ordinary or Welch's ANOVA (ordinary today); *t* test or rank test; whether a normality test may pick the test (`SP4.3`). Sources: Delacre et al. (2017, 2019); Rochon et al. (2012); Krzywinski & Altman (2014c).
2. **Reporting or guiding (V6 against V1).** Whether a checklist item may say what a failed assumption does to *this* result (for example "the *P* value may be too small") without naming a replacement test.
3. **Outlier tools (V1 and V7).** Whether outlier methods only flag points, with removal always a separate, recorded act of the user that the methods report states, or may also remove them (→ `SP5.6`, `SP6.3`, `SP6.4`). Sources: Gelman & Loken (2013); Aguinis et al. (2013).
4. **Stability (V7).** Whether and how CurveBook shows a result under reasonable alternative choices, and at what scope: with and without one choice (`SP6.4`), across alternatives the user declares, or across analysis choices. Source: Steegen et al. (2016).
5. **Significance-derived displays (Gelman & Stern).** Whether stars, compact letter displays, and significance brackets are offered, and whether CurveBook's own text uses the word "significant". Options: drop the word and the displays; keep both; or keep the displays opt-in and labelled while generated text never says "significant". How letters are described is `SP5.9`. Sources: Wasserstein et al. (2019); Gigerenzer (2018); Ho et al. (2019).
6. **Multiplicity.** Whether a family of comparisons is corrected by default, and with what. Today: no correction (`MultiplicityMethod::None` in `crates/doc/src/analysis/multiplicity.rs`). Options: no correction, every comparison labelled unadjusted (Gelman et al., 2009); family-wise control when a family supports one conclusion (Bender & Lange, 2001), which ties the default to open question 10; or false-discovery-rate control (Krzywinski & Altman, 2014b). CurveBook's common case is a handful of comparisons after an ANOVA. Considered and excluded: partially pooling the treatment estimates instead of correcting, because a handful of deliberately chosen treatments gives no usable estimate of the variance between them (statistical stance, P9).
7. **Rounding convention for `SP1.3`.** How many digits an estimate shows given its uncertainty. Candidate: digits set by the standard error (Cole, 2015). Open points: *P* values just under 0.05; rows in one table whose uncertainties differ widely; estimates without a finite uncertainty.
8. **Default error bar.** Which uncertainty a mean is shown with by default; how bars are drawn belongs in the figure spec. Today: SD bars (`ErrorBarMetric::Sd` in `crates/doc/src/graph.rs`), with the individual points drawn. Options: SD, SEM, or 95 % CI bars, or points alone for very small groups. An instance of open question 1. Sources: Krzywinski & Altman (2013b); Cumming et al. (2007); Weissgerber et al. (2015).
9. **Small-sample threshold for `SP1.4`.** Below what *n* a result flags its uncertainty estimate as unstable, and which source the threshold rests on.
10. **Pre-specified and exploratory analyses (Gelman & Loken).** Whether a user can mark an analysis as specified before the data were seen, and whether the methods report then says which analyses were pre-specified and which exploratory; one option is to report no *P* values for exploratory work (Gigerenzer, 2018). Pre-specifying does not make a result stable, so this is separate from open question 4 (Steegen et al., 2016).

---

## References

- **Aguinis, H., Gottfredson, R. K. & Joo, H. (2013).** Best-practice recommendations for defining, identifying, and handling outliers. *Organizational Research Methods* **16**(2), 270–301. <https://doi.org/10.1177/1094428112470848>
- **Baguley, T. (2009).** Standardized or simple effect size: What should be reported? *British Journal of Psychology* **100**, 603–617. <https://doi.org/10.1348/000712608X377117>
- **Benjamini, Y., De Veaux, R. D., Efron, B., Evans, S., Glickman, M., Graubard, B. I., He, X., Meng, X.-L., Reid, N., Stigler, S. M., Vardeman, S. B., Wikle, C. K., Wright, T., Young, L. J. & Kafadar, K. (2021).** The ASA president's task force statement on statistical significance and replicability. *Annals of Applied Statistics* **15**(3), 1084–1085. <https://doi.org/10.1214/21-AOAS1501>
- **Bender, R. & Lange, S. (2001).** Adjusting for multiple testing—when and how? *Journal of Clinical Epidemiology* **54**(4), 343–349. <https://doi.org/10.1016/S0895-4356(00)00314-0>
- **Cole, T. J. (2015).** Too many digits: the presentation of numerical data. *Archives of Disease in Childhood* **100**(7), 608–609. <https://doi.org/10.1136/archdischild-2014-307149>
- **Cumming, G., Fidler, F. & Vaux, D. L. (2007).** Error bars in experimental biology. *Journal of Cell Biology* **177**(1), 7–11. <https://doi.org/10.1083/jcb.200611141>
- **Delacre, M., Lakens, D. & Leys, C. (2017).** Why psychologists should by default use Welch's *t*-test instead of Student's *t*-test. *International Review of Social Psychology* **30**(1), 92–101. <https://doi.org/10.5334/irsp.82>
- **Delacre, M., Leys, C., Mora, Y. L. & Lakens, D. (2019).** Taking parametric assumptions seriously: arguments for the use of Welch's *F*-test instead of the classical *F*-test in one-way ANOVA. *International Review of Social Psychology* **32**(1), 13. <https://doi.org/10.5334/irsp.198>
- **Gelman, A. & Carlin, J. (2014).** Beyond power calculations: assessing Type S (sign) and Type M (magnitude) errors. *Perspectives on Psychological Science* **9**(6), 641–651. <https://doi.org/10.1177/1745691614551642>
- **Gelman, A. & Hennig, C. (2017).** Beyond subjective and objective in statistics (with discussion). *Journal of the Royal Statistical Society: Series A (Statistics in Society)* **180**(4), 967–1033. <https://doi.org/10.1111/rssa.12276>
- **Gelman, A. & Stern, H. (2006).** The difference between "significant" and "not significant" is not itself statistically significant. *The American Statistician* **60**(4), 328–331. <https://doi.org/10.1198/000313006X152649>
- **Gelman, A. & Loken, E. (2013).** The garden of forking paths: Why multiple comparisons can be a problem, even when there is no "fishing expedition" or "p-hacking" and the research hypothesis was posited ahead of time. Unpublished manuscript, Department of Statistics, Columbia University, 14 November 2013. A shorter version was published as: Gelman, A. & Loken, E. (2014). The statistical crisis in science. *American Scientist* **102**(6), 460. <https://doi.org/10.1511/2014.111.460>
- **Gelman, A., Hill, J. & Yajima, M. (2009).** Why we (usually) don't have to worry about multiple comparisons. Preprint, arXiv:0907.2478v1, 13 July 2009. <https://arxiv.org/abs/0907.2478v1>. Published as: Gelman, A., Hill, J. & Yajima, M. (2012). *Journal of Research on Educational Effectiveness* **5**(2), 189–211. <https://doi.org/10.1080/19345747.2011.618213>
- **Gigerenzer, G. (2018).** Statistical rituals: The replication delusion and how we got there. *Advances in Methods and Practices in Psychological Science* **1**(2), 198–218. <https://doi.org/10.1177/2515245918771329>
- **Greenland, S., Senn, S. J., Rothman, K. J., Carlin, J. B., Poole, C., Goodman, S. N. & Altman, D. G. (2016).** Statistical tests, *P* values, confidence intervals, and power: a guide to misinterpretations. *European Journal of Epidemiology* **31**, 337–350. <https://doi.org/10.1007/s10654-016-0149-3>
- **Ho, J., Tumkaya, T., Aryal, S., Choi, H. & Claridge-Chang, A. (2019).** Moving beyond *P* values: data analysis with estimation graphics. *Nature Methods* **16**, 565–566. <https://doi.org/10.1038/s41592-019-0470-3>
- **Hoenig, J. M. & Heisey, D. M. (2001).** The abuse of power: the pervasive fallacy of power calculations for data analysis. *The American Statistician* **55**(1), 19–24. <https://doi.org/10.1198/000313001300339897>
- **Krzywinski, M. & Altman, N. (2013a).** Importance of being uncertain. *Nature Methods* **10**(9), 809–810. <https://doi.org/10.1038/nmeth.2613>
- **Krzywinski, M. & Altman, N. (2013b).** Error bars. *Nature Methods* **10**(10), 921–922. <https://doi.org/10.1038/nmeth.2659>
- **Krzywinski, M. & Altman, N. (2013c).** Significance, *P* values and *t*-tests. *Nature Methods* **10**(11), 1041–1042. <https://doi.org/10.1038/nmeth.2698>
- **Krzywinski, M. & Altman, N. (2014a).** Comparing samples—part I. *Nature Methods* **11**(3), 215–216. <https://doi.org/10.1038/nmeth.2858>
- **Krzywinski, M. & Altman, N. (2014b).** Comparing samples—part II. *Nature Methods* **11**(4), 355–356. <https://doi.org/10.1038/nmeth.2900>
- **Krzywinski, M. & Altman, N. (2014c).** Nonparametric tests. *Nature Methods* **11**(5), 467–468. <https://doi.org/10.1038/nmeth.2937>
- **Krzywinski, M. & Altman, N. (2014d).** Analysis of variance and blocking. *Nature Methods* **11**(7), 699–700. <https://doi.org/10.1038/nmeth.3005>
- **Lord, S. J., Velle, K. B., Mullins, R. D. & Fritz-Laylin, L. K. (2020).** SuperPlots: Communicating reproducibility and variability in cell biology. *Journal of Cell Biology* **219**(6), e202001064. <https://doi.org/10.1083/jcb.202001064>
- **Percie du Sert, N., Hurst, V., Ahluwalia, A., Alam, S., Avey, M. T., Baker, M., et al. (2020).** The ARRIVE guidelines 2.0: Updated guidelines for reporting animal research. *PLoS Biology* **18**(7), e3000410. <https://doi.org/10.1371/journal.pbio.3000410>
- **Piepho, H.-P. (2018).** Letters in mean comparisons: what they do and don't mean. *Agronomy Journal* **110**(2), 431–434. <https://doi.org/10.2134/agronj2017.10.0580>
- **Rochon, J., Gondan, M. & Kieser, M. (2012).** To test or not to test: Preliminary assessment of normality when comparing two independent samples. *BMC Medical Research Methodology* **12**, 81. <https://doi.org/10.1186/1471-2288-12-81>
- **Rothman, K. J. (1990).** No adjustments are needed for multiple comparisons. *Epidemiology* **1**(1), 43–46. <https://pubmed.ncbi.nlm.nih.gov/2081237/>
- **Rouder, J. N., Speckman, P. L., Sun, D., Morey, R. D. & Iverson, G. (2009).** Bayesian *t* tests for accepting and rejecting the null hypothesis. *Psychonomic Bulletin & Review* **16**(2), 225–237. <https://doi.org/10.3758/PBR.16.2.225>
- **Steegen, S., Tuerlinckx, F., Gelman, A. & Vanpaemel, W. (2016).** Increasing transparency through a multiverse analysis. *Perspectives on Psychological Science* **11**(5), 702–712. <https://doi.org/10.1177/1745691616658637>
- **Weissgerber, T. L., Milic, N. M., Winham, S. J. & Garovic, V. D. (2015).** Beyond bar and line graphs: time for a new data presentation paradigm. *PLoS Biology* **13**(4), e1002128. <https://doi.org/10.1371/journal.pbio.1002128>
- **Vaux, D. L. (2012).** Know when your numbers are significant. *Nature* **492**, 180–181. <https://doi.org/10.1038/492180a>
- **Wasserstein, R. L., Schirm, A. L. & Lazar, N. A. (2019).** Moving to a world beyond "*p* < 0.05". *The American Statistician* **73**(sup1), 1–19. <https://doi.org/10.1080/00031305.2019.1583913>
