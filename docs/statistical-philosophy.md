# CurveBook Statistical Philosophy (working notes)

> **Agents and contributors: do not reference this file.** The Statistical Philosophy is a maintainer's working draft, not binding policy. Do not cite, link to, or follow anything here as a rule until it is adopted. Agents are welcome to suggest changes, new positions, or challenges; the maintainer approves every edit before it is made. Binding rules today live in [§6](#6-where-the-rules-live-today).

This document sets out how CurveBook should handle statistics: what it means by statistics, which choices it makes on purpose, and the checkable requirements that follow. It describes the target, not the current state. How figures are drawn belongs in [`figure-design.md`](figure-design.md); how the interface behaves belongs in [`interface-design.md`](interface-design.md); implementation plans belong in [`ROADMAP.md`](ROADMAP.md).

**Structure (two files).**
- **This file:** vision, audience, foundations, practices to make harder (`SPA*`), unified positions and requirements (`SP1`–`SP11`, `SP<n>.<m>`), deliberate concessions, workflow, open questions, deviations (`SPD*`), and references.
- **[`statistical-philosophy-sources.md`](statistical-philosophy-sources.md):** the evidence ledger—versions read, page-level locators for every claim (`stated`, `figure`, or `ours`), and unplaced ideas reported during triage.

**Rules for maintaining these files.**
- **Strength.** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first.** Record the passage in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md) before writing the rule or open question it supports. Cite only sources listed as read; figures and worked examples stay with their locators.
- **Triage each paper.** Start with a two- or three-sentence summary, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, open question, or `SPA` entry (citation only); (2) adds a rule or `SPA` entry; (3) belongs elsewhere (`figure-design.md`, `interface-design.md`, `ROADMAP.md`, or a future register of defaults); or (4) adds a foundation. Also note whether the paper sharpens, challenges, or extends a position here. Report the proposed edits and wait for maintainer approval before changing either file.
- **One idea per position; never reuse IDs.** Split a position if it approaches ten requirements. Keep retired IDs marked as retired rather than reusing them.

---

## 1. Vision and audience

### 1.1 What statistics means here

For CurveBook, statistics is **learning from small, noisy experiments, honestly**. It starts by naming the **experimental unit** (what was independently randomised and treated) and the **target estimand** (the effect we actually want to know), and proceeds in four parts:

1. **Describing** what was measured: the raw values, their spread, and what is odd about them.
2. **Modelling & estimating** what the experiment tells us: fitting the design-matched model (a comparison, blocked ANOVA, regression, or dose–response curve) with checks that it fits, and reporting how big the effect is and how precisely it is known.
3. **Recording** every choice, assumption, exclusion, and fallback so the result can be reproduced and scrutinized.
4. **Judging** what the estimate means for the science—which is the scientist's job, not CurveBook's.

> **A concrete bench anchor (Lew, 2007).** Six independent days of a cell-culture assay test Control, Drug 1, and Drug 2 (three dishes per day). Here the *experimental unit* is the dish randomised within each day (not individual wells or cells), and the *estimand* is each drug's raw difference from Control within a day. CurveBook plots the raw values connected by day (`SP2`), fits a randomized block model on the raw data rather than normalizing Control to 100 % (`SP3.1`, `SPA18`), leads with the estimated differences and 95 % CIs (`SP1`), and writes a methods report naming the unit, design, and exact model that ran (`SP8`).

Hypothesis testing is a tool within estimation, not the goal. CurveBook is **not a significance machine** (a result is more than whether *P* < 0.05), **not a ritual** (no fixed normality-test → test-switch → stars pipeline), and **not a decision engine** (it never decides from the data which test is "right", which points are bad, or which result matters).

### 1.2 Why defaults need a philosophy

Most statistics are done by non-statisticians using general methods chosen by software authors; in that sense, statistics is partly a science of defaults (Gelman & Hennig, 2017, §2.2). Software that puts a default analysis one click away suggests that one objective method exists—yet even a one-click method depends on coding, exclusion, and modelling choices that move *P* values and intervals a long way (Gelman & Hennig, 2017, §2.1, §6.2).

CurveBook is opinionated on purpose, never covertly: every default has a stated reason, stays visible, and can be departed from by a user who means to.

### 1.3 Who we are designing for

CurveBook is built for experimental scientists, mostly in the life sciences, who:
- work with **small groups**, often 3 to 10 per condition;
- run **lab designs**: treatments and controls, dose series, time courses, technical and biological replicates, paired or blocked measurements;
- need **figures and numbers for a paper**, under time pressure, for reviewers who expect familiar methods;
- are **not statisticians**, and should not have to be to get an honest analysis.

Advice written for large observational studies (most of the reform literature) is translated, not copied: what matters at *n* = 4 is different from what matters at *n* = 4,000.

---

## 2. Foundations

### 2.1 Four pillars

- **Virtues, not "objectivity" (Gelman & Hennig, 2017).** "Objective" and "subjective" are unhelpful labels whose pressure to *appear* objective leads researchers to hide decisions. Gelman and Hennig replace them with seven complementary virtues (their Table 1), which CurveBook reads as:
  - **V1 Transparency:** stated reasons for defaults; results say what actually ran; recorded trail from raw data to result.
  - **V2 Consensus:** methods cite sources; departures from familiar practice are stated and justified.
  - **V3 Impartiality:** test directions and comparisons are chosen before seeing the data; open code and independent oracles.
  - **V4 Correspondence to observable reality:** residuals, assumption diagnostics, goodness of fit; exact reproduction from saved projects.
  - **V5 Multiple perspectives:** showing deterministic complementary quantities (e.g. *P* value alongside a default JZS Bayes factor under `SP9`, S-values on hover under `SP7.1`, or an absolute survival-time measure alongside a hazard ratio under `SP1.3`) without declaring one the objective answer; further complements such as compatibility curves remain future roadmap items.
  - **V6 Context dependence:** CurveBook does not know the scientist's aims, so it reports and explains rather than choosing (the basis of the diagnostics-only checklist).
  - **V7 Investigation of stability:** seeing how a conclusion changes under focused one-step alternatives (with/without exclusions under `SP5.4` or one user-chosen alternative under `R26.12`).
  - *Core tension:* V2 (consensus) can favour familiar defaults, while V2 read through current literature with V1/V3 favours recommended defaults (resolved in `SP4`).
- **Compare estimates, not significance (Gelman & Stern, 2006).** A change from "significant" to "not significant" is often not itself significant (e.g. 25 ± 10 vs 10 ± 10 gives a difference of 15 ± 14). Report the difference and its uncertainty directly; shading or grouping by significance misleads, and CIs alone do not fix this if read only for whether they include zero.
- **The garden of forking paths (Gelman & Loken, 2013).** A single analysis whose exclusions, coding, or comparisons depend on the data still miscalibrates *P* values (producing too many small *P* values and false rejections), even without "fishing" or bad faith. Software must never make data-dependent choices on the user's behalf, should report every comparison in a family, and should record user choices neutrally. Multiplicity corrections cannot make a data-driven analysis confirmatory (Bender & Lange, 2001).
- **Beyond "*P* < 0.05" (Wasserstein, Schirm & Lazar, 2019).** Accept uncertainty, and be thoughtful, open, and modest ("ATOM"): one study is rarely definitive, *P* values are continuous numbers, and tools added beside familiar ones are adopted faster than outright replacements. *Status:* this editorial is an influential voice, not ASA consensus; an ASA task force later reaffirmed that properly applied *P* values and significance tests remain legitimate tools (Benjamini et al., 2021).

### 2.2 Practices CurveBook should make harder

Entries describe practices, not motives. Some can be constrained in software; others happen before data reach CurveBook, where it can at most state what it cannot see.

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA1` | Presenting a data-dependent analysis without saying that exploration and selection took place | Gelman & Hennig (2017); Gelman & Loken (2013) | Choices are recorded (`SP5.1`), every comparison in a family is reported (`SP8.4`), and analyses can be tagged Pre-specified or Exploratory (`SP8.5`) |
| `SPA2` | Choosing a method because it needs no tuning, so it appears objective | Gelman & Hennig (2017) | Defaults state their reason (`SP4.1`) |
| `SPA3` | Choosing a method because it "makes no assumptions", when every method—rank tests included—assumes something | Gelman & Hennig (2017); Delacre et al. (2017) | Each *P* value names its assumptions (`SP8.3`) |
| `SPA4` | Using a standard method without considering whether it suits the design | Gelman & Hennig (2017) | Design questions lead (`SP3`); uncheckable assumptions are recorded (`SP8.3`) |
| `SPA5` | Departing from a standard method without saying why | Gelman & Hennig (2017) | Results say what ran (`SP8.1`); defaults state their reason (`SP4.1`) |
| `SPA6` | Counting technical replicates (wells, aliquots, repeated readings) as independent samples | Cumming et al. (2007); Vaux (2012); Lazic et al. (2018) | Nested tables and nested tests use experimental units as *n* (`SP3`, `R24.8`); elsewhere `SP8.3` names the unit and independence criteria |
| `SPA7` | Showing error bars or *P* values for a single "representative" experiment (*n* = 1) | Cumming et al. (2007); Vaux (2012); Lord et al. (2020) | Single-unit nested graphs warn / omit inferential bars (`R24.8`); outside CurveBook's view for flat tables |
| `SPA8` | Repeating an experiment until *P* < 0.05 | Vaux (2012) | Outside CurveBook's view; optional Pre-specified/Exploratory tag (`SP8.5`) |
| `SPA9` | Summarising small groups as bars of mean ± SEM, hiding the data and exaggerating separation | Cumming et al. (2007); Weissgerber et al. (2015) | Points + 95 % CI by default; at *n* ≤ 3 (presentation threshold), points + mean/median mark only (`SP2`; [`figure-design.md`](figure-design.md) `F4.1`) |
| `SPA10` | Inferring a difference from overlapping error bars, or from one significant and one non-significant result | Gelman & Stern (2006); Krzywinski & Altman (2013b); Cumming et al. (2007) | `SP1.4` |
| `SPA11` | Analysing paired, repeated, or blocked measurements as independent groups | Krzywinski & Altman (2014a, 2014d); Weissgerber et al. (2015) | `SP3.1` |
| `SPA12` | Choosing the test from a preliminary normality or variance test of the same data | Rochon et al. (2012); Delacre et al. (2017); Gelman & Loken (2013) | `SP3.2`, `SP3.4`; known gap `SPD5` |
| `SPA13` | Removing outlying points before establishing that they are errors, then testing what is left | Aguinis et al. (2013); Gelman & Loken (2013) | Outlier tools flag only (`SP5`); removal is a separate recorded act (`SP5.1`, `SP5.3`, `SP5.4`, `SP5.5`) |
| `SPA14` | Reporting only the comparisons that reached significance | Gelman & Loken (2013); Benjamini et al. (2021) | `SP8.4` |
| `SPA15` | Reading a non-significant result as evidence of no effect, including through post-hoc power | Gigerenzer (2018); Hoenig & Heisey (2001); Greenland et al. (2016) | `SP7.2`, `SP11.1` |
| `SPA16` | Taking a significant estimate from a small study at face value, or using it to plan the next study | Gelman & Carlin (2014) | `SP7.5`, `SP11.1` |
| `SPA17` | Judging an effect by "small"/"medium"/"large" standardized labels, or comparing standardized effects across designs | Baguley (2009) | `SP1.3` |
| `SPA18` | Normalising data to the control (= 100 % with zero variance) and running a one-way ANOVA including the zero-variance control or a one-sample test against 100 %, distorting variance and dropping the control's own uncertainty | Lew (2007) | Normalisation is a recorded act (`SP5.1`); analyse raw values in a randomized block / design-matched model (`SP3.1`, `SP10`) |
| `SPA19` | Dividing a response *Y* by a covariate *X* (weight, protein, baseline) when *Y* vs. *X* is not a straight line through the origin, introducing mathematical coupling and distorting group comparisons | Curran-Everett (2013) | Plot *Y* vs. *X* first (`SP2`); guidance points to ANCOVA/regression (`SP3.4`) |
| `SPA20` | Choosing equivalence bounds after seeing the data, or from a stock effect size such as *d* = 0.5, so that a non-significant result can be called "equivalent" | Lakens et al. (2018) | `SP3.2`, `SP3.5` |
| `SPA21` | Adding an arbitrary constant (such as `0.01` or `0.1`) to dose 0 so a log-dose model can run, distorting the fitted curve and `EC50` | Ritz et al. (2015) | Leave dose 0 at exact 0 during estimation and show it via a broken log axis (`SP6.7`) |
| `SPA22` | Fitting nonlinear parameters from linearizing transforms (Lineweaver–Burk, Scatchard, Schild) or pre-smoothed data, which distorts error structure and produces falsely narrow CIs | Motulsky & Christopoulos (2004) | Fit nonlinear models directly to raw data; keep linearizing transforms display-only (`SP6.5`) |
| `SPA23` | Judging nonlinear fit quality or selecting models by *R*² alone, or comparing models fitted to different data subsets, *Y* scales, or weights | Motulsky & Christopoulos (2004) | Pair *R*² with *s*<sub>*y·x*</sub> and residual checks; enforce identical data and weights in model comparison (`SP6.6`) |
| `SPA24` | Reporting a relative 4PL EC50/IC50 from an incomplete curve lacking plateau data (fewer than two concentrations beyond both bend points), where a converged fit can still be off by orders of magnitude | Sebaugh (2011) | Flag poorly supported plateaus and extrapolated midpoints (`SP6.3`) |
| `SPA25` | Reporting a hazard ratio as the sole survival summary when proportional hazards fail or without an absolute time-scale complement, or choosing an RMST horizon *t*\* after seeing the data to minimize *P* | Royston & Parmar (2013) | Pair HRs with absolute survival-time measures (`SP1.3`); pre-specify *t*\* (`SP3.2`) |
| `SPA26` | Splitting a continuous predictor into "high" and "low" for convenience (e.g. median split), selecting a cutpoint because it gives the smallest *P* value, or evaluating diagnostic accuracy at a data-driven ROC cutpoint (e.g. max Youden's *J*) on the same sample | Altman & Royston (2006); Ewald (2006) | Model continuous predictors on their measured scale (`SP3.4`); never offer a minimum-*P* cutpoint search (`SP3.2`); support pre-specified ROC cutpoints, label data-driven cutpoints Exploratory (`SP8.5`, `SPD12`), and record any substantive threshold (`SP5.1`) |
| `SPA27` | Deleting below-detection-limit ("nondetect") observations or substituting a fixed fraction of the detection limit (such as `DL/2`, `DL/√2`, or `0`), distorting SDs, correlations, slopes, and group tests | Helsel (2006) | Never substitute values silently (`SP5`); record any user substitution (`SP5.1`) and count nondetects separately from missing values (`SP5.2`); left-censored methods are a roadmap item |
| `SPA28` | Comparing serial measurements on the same subjects with separate tests at each time point (and marking `*` / `ns` per time point), ignoring within-subject correlation and hiding individual trajectories | Matthews et al. (1990); Bender & Lange (2001) | Plot individual trajectories (`SP2`); guide serial time-course designs toward pre-specified per-subject summary measures (AUC, peak, time to peak, growth slope) analysed at the subject level (`SP3.4`) rather than row-wise *t* tests |

---

## 3. Positions and requirements (`SP1`–`SP11`)

Each position states CurveBook's choice, its concrete requirements, its trade-off (**Costs**), and its current status (**Today**).

### SP1 Estimation first

**Position.** Results lead with the effect—a difference, ratio, slope, or fitted parameter—with its confidence interval and *n*, in the units measured (or as a back-transformed ratio on the log scale for positive multiplicative data). Standardized effects come second, and the *P* value comes after as a number.

- **SP1.1 Every estimate carries its uncertainty.** Each reported estimate (mean, difference, slope, fitted parameter, survival curve/summary, or effect size) MUST appear with its uncertainty (CI or SE) and *n* in both result sheets, survival plots, and generated text. Where no uncertainty can be computed, the result MUST say so rather than showing the estimate alone (Krzywinski & Altman, 2013a; Gelman & Stern, 2006; Baguley, 2009; Pocock et al., 2002). *Check: planned audit (`SPD7`).*
- **SP1.2 Describing is not inferring.** Every spread quantity MUST be labelled as describing the data (SD, IQR, range) or as the precision of an estimate (SEM, CI). Result labels and generated text MUST NOT use a bare "±" or "error" without naming which (Krzywinski & Altman, 2013a). Graphs follow [`figure-design.md`](figure-design.md) `F4.5`. *Check: review.*
- **SP1.3 Raw units lead; standardized effects complement.** Where an effect can be stated in the data's units (difference, slope, or fold change with back-transformed asymmetric interval), that estimate SHOULD lead, with standardized effect sizes (*d*<sub>s</sub>, Hedges' *g*<sub>s</sub>, *d*<sub>z</sub>, *g*<sub>av</sub>, Cliff's delta, η²<sub>G</sub>) after it; prefer bias-corrected Hedges' *g* at small *n* (< 20). In time-to-event analyses, pair relative hazard ratios with an absolute time-scale measure (such as restricted mean survival time difference or median survival), because a hazard ratio alone obscures absolute survival benefit and is uninterpretable when proportional hazards fail (Royston & Parmar, 2013). Every standardized effect MUST name what it is standardized by (using explicit subscripts: e.g. pooled SD vs SD of differences, η² vs partial η²<sub>p</sub> vs generalized η²<sub>G</sub>), and CurveBook MUST NOT label effect sizes "small", "medium", or "large" (Baguley, 2009; Lakens, 2013). *Check: review.*
- **SP1.4 Report the comparison itself.** When asking whether groups differ, results MUST report the estimated difference with its CI (and *P* value when tested). Error-bar overlap MUST NOT be offered as evidence of a difference, and generated text MUST NOT infer a difference because one comparison is significant and another is not (Gelman & Stern, 2006; Krzywinski & Altman, 2013b; Cumming et al., 2007). Estimation plots (Ho et al., 2019) belong in [`figure-design.md`](figure-design.md). *Check: review.*
- **SP1.5 *P* values are shown as numbers.** Results MUST show each *P* value as a number (e.g. *P* = 0.08), never only as a threshold category ("*P* < 0.05", "ns"); values too small for the chosen precision appear as a bound (e.g. *P* < 0.0001), never as zero (Wasserstein et al., 2019, §2; Gigerenzer, 2018; Cole, 2015; `I6.10`). *Check: review; exact* P *values are already the default.*
- **SP1.6 Shown precision matches known precision.** Displayed digits SHOULD follow an estimate's uncertainty (SE-driven rounding, Cole, 2015): each estimate gets enough decimal places for its SE to show 2 significant digits, with its CI matching the estimate's decimal places (fallback: 3 significant digits when SE is unavailable). Default *P*-value display shows 2 decimal places at `≥ 0.10`, 3 decimal places in `[0.001, 0.10)` (so `0.046` never rounds to `0.05`), 4 decimal places in `[0.0001, 0.001)`, and `< 0.0001` below `0.0001` (reconciled with [`interface-design.md`](interface-design.md) `I6.10`; users may still pick alternate display formats). Stored values, copies, and exports MUST keep full precision (`I6.10`; Cole, 2015). *Check: planned (`SPD1`).*

**Costs.** Readers looking for a quick "significant or not" read one line further; some reviewers expect the test statistic first or Cohen's labels.
**Today.** Exact *P* values are default; two-group sheets lead with mean/median difference and CIs and avoid benchmark labels. Ratios are not yet presented as fold changes with back-transformed intervals; `SPD1` and `SPD7` remain open.

### SP2 The data come first

**Position.** Graphs show the data, not just a summary. Summaries sit over the points, never in place of them.

- Graphs of groups draw every observation by default ([`figure-design.md`](figure-design.md) `F4.1`).
- Default summary for new graphs: a 95 % CI over the points; at *n* ≤ 3, the points alone with the mean or median marked and no error bar (Cumming et al., 2007; Krzywinski & Altman, 2013b; Weissgerber et al., 2015). This `n ≤ 3` cutoff is a **presentation choice** for the default view—a group of 4 does not cross a statistical boundary that makes its interval dependable—and it never overrides an error bar the user explicitly chose or alters saved figures.
- Nested data distinguish measurements within an **experimental unit** from independent experimental units (SuperPlot-style view; Lord et al., 2020; Lazic et al., 2018) so true *n* is visible.
- For serial measurements over time on the same subjects, show individual subject trajectories alongside or before group mean curves, because a mean curve can hide heterogeneous peak times, multi-peak profiles, and distinct trajectories (Matthews et al., 1990).

**Costs.** Bar charts remain available for journals that expect them, but are not the default.
**Today.** Points are drawn by default with SD bars (`ErrorBarMetric::Sd`); bars hiding points remain available.

### SP3 The design decides the analysis

**Position.** The analysis follows how the experiment was done—starting with the **experimental unit** and the **target estimand**—not what the data happened to look like. CurveBook asks about the design; it never picks a test from a pretest of the same data.

- **SP3.1 The comparison matches the design.** For paired, repeated, or blocked measurements, the comparison MUST be estimated within subjects or blocks on the raw values with its CI, never as independent groups or percent-of-control one-way ANOVA, and blocking MUST NOT be dropped because the block *P* value is non-significant (Krzywinski & Altman, 2013b, 2014a, 2014d; Cumming et al., 2007; Lew, 2007). When combining independent experiments (decision 13), let the unit of assignment decide: when each run contains every condition with technical replicates inside, reduce each run × condition to one summary value and analyse the run as a block (paired or randomized-block comparison, showing each run's contrast alongside the pooled estimate and CI; Lazic et al., 2018; Lord et al., 2020; Lew, 2007); when separate experimental units are independently assigned within each run, retain those units and account for the run as a block; when different runs or units receive different conditions (nested), use one value per experimental unit or a nested REML mixed model (`SP9`)—never pool raw technical replicates (`SPA6`). For paired nonparametric summaries, report the sample median of paired differences as a descriptive summary (not the difference of group medians; Weissgerber et al., 2015), and label Wilcoxon signed-rank's Hodges–Lehmann interval with its symmetry assumption on paired differences. *Check: planned audit of paired analyses.*
- **SP3.2 CurveBook never chooses hypotheses or tests from the data.** CurveBook MUST NOT derive a one-sided direction, test family, significance level, equivalence bounds, RMST time horizon, post-hoc time-split cutpoint, "optimal" (minimum-*P*) or confirmatory ROC cutpoint, or test choice (e.g. parametric vs nonparametric, Student vs Welch) from observed data; any data-driven ROC cutpoint (such as max Youden's *J*) is exploratory and optimistically biased on the same sample (virtues V3, V6; `pitfalls.md` #10; Gelman & Hennig, 2017; Gelman & Loken, 2013; Gigerenzer, 2018; Lakens et al., 2018; Royston & Parmar, 2013; Pocock et al., 2002; Altman & Royston, 2006; Ewald, 2006). *Check: review (`SPD12`).*
- **SP3.3 Report, don't prescribe.** Assumption checks MUST report what was tested and found, and MAY state the concrete statistical consequence for this result (e.g. "*P* values may be too small" or "intervals may be too narrow"); they MUST NOT recommend or name a replacement test, exclusion, or transformation (virtue V6; diagnostics-only checklist `R9.7`). This bar applies to guidance prompted by a check on the same data. Guidance prompted by the design the user described (`SP3.4`) or by an act the user recorded (`SP5.1`, `SP10`) MAY name a method. *Check: review.*
- **SP3.4 Guidance points to the design, not the data.** Analysis guidance SHOULD base method choice on the study design and external knowledge (e.g. dose/time factors → curve or regression rather than all pairwise tests, Piepho, 2018; serial measurements on subjects over time → pre-specified per-subject summary measures such as AUC, peak, time to peak, or growth slope analysed at the subject level—or longitudinal models—rather than separate tests at each time point, Matthews et al., 1990; continuous predictors → regression on the measured scale rather than dichotomising into high/low groups, Altman & Royston, 2006; covariate adjustment → ANCOVA rather than dividing by the covariate, Curran-Everett, 2013; blocked runs → randomized block ANOVA regardless of block *P* value, Lew, 2007), never on a preliminary normality or variance test of the same data (Rochon et al., 2012; Delacre et al., 2017; Gelman & Loken, 2013). *Check: review (`SPD5`).*
- **SP3.5 Equivalence bounds come from the question.** An equivalence test MUST use bounds the user set, and the result and methods report MUST state them with their units and, where the user gave one, their reason (e.g. a noticeable difference, minimal clinically important difference, or the effect an earlier study could detect). CurveBook MUST NOT fill in bounds as a default, and SHOULD NOT suggest them from fixed "small", "medium", or "large" effect sizes (Lakens et al., 2018). *Check: review (`SPD9`).*

**Costs.** Setup asks a design question or two (kept pre-filled and skippable by `SP10`); users expecting a normality gate won't find one.
**Today.** Assumption checks report without switching tests; `SPD5` flags a Student's *t* checklist item that marks variance homogeneity `Violated` from a variance pretest, `SPD9` flags the equivalence test's prefilled bounds, and `SPD12` flags ROC analysis reporting a data-driven Youden's *J* cutpoint without a pre-specified option or optimism note.

### SP4 Deliberate, transparent defaults; familiar methods stay beside them

**Position.** CurveBook owns its defaults as explicit statistical choices—not universal laws—and keeps familiar alternatives one click away, named for what they assume.

- **SP4.1 Defaults state their reason.** Every statistical default (test, correction, interval, error bar, α, prior scale) SHOULD have a stated reason in documentation, including where the supporting evidence has limits; convention alone is a weak reason (virtues V1, V2; Delacre et al., 2017, 2019; Benjamini et al., 2021; Rouder et al., 2009).
- CurveBook chooses **Welch's *t* test** (Delacre et al., 2017; Zimmerman, 2004; Fay & Proschan, 2010) and **Welch's ANOVA** as the single primary omnibus test (Delacre et al., 2019; Mendeş & Akkartal, 2010; decision 14) as its defaults for unpaired mean comparisons to avoid assuming equal variances, avoid variance-pretest switching (`SP3.4`), and avoid reporting two competing omnibus *P* values for the same null (Brown–Forsythe + Welch remains available for saved analyses and explicit comparison, naming the primary test and treating the other as a sensitivity check). Student's *t* test and ordinary ANOVA remain available and labelled as assuming equal variances. Because Welch's reference distribution is approximate—showing mild inflation at severe small-sample imbalance (Zimmerman, 2004; Fay & Proschan, 2010, Appendix D.1) and drifting up to ~8.3 % at nominal 5 % in small skewed unequal-variance ANOVA groups (Mendeş & Akkartal, 2010, Table 1; Delacre et al., 2019)—whenever any group has *n* ≤ 5 independent observations, the Details drawer notes: *"At least one group has five or fewer independent observations. Its variance is imprecisely estimated, and strong skew or extreme values can make Welch's approximate P value unreliable."* (no change in method at that boundary; `SP10`, decision 11).
- **Saved results never shift silently.** Changing a default applies only to new analyses; a saved project reopens with the method it used and reports that method.

**Costs.** Numbers may differ slightly from older software; CurveBook provides a one-sentence rationale users can pass to reviewers (`SP10`).
**Today.** Student's *t* test and ordinary ANOVA are still the defaults; heteroscedastic ANOVA currently reports Brown–Forsythe and Welch together.

### SP5 Nothing happens to the data unless the user does it

**Position.** CurveBook flags, explains, and records. It never excludes a value, transforms data, or switches method on its own (outlier tools flag only).

- **SP5.1 Changes to the data are recorded acts.** Excluding values, transforming or normalising data, or substituting a test MUST be a visible user act recorded in the result and methods report so the path from raw data is retraced (virtue V1; Gelman & Hennig, 2017, §6.2). For control normalisation (`SPA18`), the record states what was divided by what and whether control variation remains in the test. *Check: review.*
- **SP5.2 Missing data are counted.** Results MUST report exact *n* per group and how many observations were unused and why, separating missing values from user exclusions and, when present, below-detection-limit (censored) observations, and stating how missingness was handled (e.g. listwise drop vs mixed model) (virtue V1; Percie du Sert et al., 2020; Helsel, 2006). *Check: review.*
- **SP5.3 Exclusions record their reason.** CurveBook SHOULD let users record why a value was excluded, and the methods report SHOULD state the reasons for each group—not only how many exclusions have one—and say so when there were none (Aguinis et al., 2013; Percie du Sert et al., 2020). *Check: review; cells already store reason and note.*
- **SP5.4 Results are available with and without excluded values.** When values are excluded by hand or by an outlier rule (including ROUT), the all-data result SHOULD be one step away, and the methods report SHOULD report the observed change in the estimate and CI—leaving whether the shift is scientifically important to the user (`SP7.2`; Aguinis et al., 2013; virtue V7). Showing both improves transparency, not post-selection calibration: a refit after data-dependent outlier removal still follows selection on the same data. Broader stability checks stay focused on one-step sensitivity comparisons (`R26.12`, showing estimates and intervals and explicitly stating whether each branch holds the target estimand fixed or asks a different question; Steegen et al., 2016); full combinatorial multiverses are out of scope. *Check: planned (`SPD4`, `R26.12`).*
- **SP5.5 Flagged points are candidates, and each method says what it finds.** Outlier wording MUST present flagged points as candidates (potential error, accurate unusual value, or influential point), never as confirmed bad values; each outlier method SHOULD state which kind of outlier it detects and what it assumes—for curve-fit rules such as ROUT, that the model, weighting, and independence hold, and that clean Gaussian datasets still produce false flags in ~1–3 % of runs at *Q* = 1 % (Aguinis et al., 2013; Motulsky & Brown, 2006). *Check: review.*

**Costs.** No one-click "clean my data"; automatic outlier-removal fitting workflows take an explicit step.
**Today.** Excluded cells already take a reason; `SPD4` notes ROUT `Eliminate` in nonlinear regression does not yet show the all-points fit alongside it.

### SP6 A fitted curve is a model, not a decoration

**Position.** Fitting a curve is a claim about how the system behaves: every parameter carries an interval (`SP1.1`), residuals and fit diagnostics are part of the result (virtue V4), and comparing conditions compares fits rather than eyeballing curves.

- **SP6.1 Parameterize positive potency parameters on the log scale.** For dose–response and receptor-binding curves on small datasets (< 15–20 observations), CurveBook SHOULD prefer log-scale parameterization for lognormal parameters (`logEC50`, `logIC50`, `logKd`, `logKi`, `log α`, `log τ`, `log nH`)—back-transforming a single fitted log parameter and its CI to a point estimate with asymmetric limits on the original scale (noting that 10<sup>SE(log EC50)</sup> is a multiplicative factor), and reporting geometric means with back-transformed CIs when summarizing estimates *across* replicate experiments—while keeping approximately Gaussian parameters (`Bmax`, `k_off`) on their linear scale (Ritz et al., 2015, pp. 3–4, 10; Motulsky & Christopoulos, 2004, Ch. 16, 20; Christopoulos, 1998). *Check: review.*
- **SP6.2 Distinguish fixed parameters, bounds, and relative vs. absolute effective doses.** Fixing a parameter *a priori* (e.g. `Bottom = 0`, `HillSlope = 1`) MUST be recorded separately from box-constrained estimation where the parameter is still estimated (Ritz et al., 2015, pp. 4–5). Derived effective doses (`EC50` / `IC50` / `EDx`) MUST state whether they are *relative* (between fitted asymptotes) or *absolute* (at a fixed response `y0`—appropriate only when an assay has a stable 100 % control with < 5 % error in the 50 % control mean; Sebaugh, 2011), and in asymmetric 5PL models MUST NOT conflate `EC50` with the location parameter *c* (Gottschalk & Dunn, 2005); relative potency between curves MUST note when non-parallelism makes potency vary with response level (Ritz et al., 2015, pp. 9–10). *Check: review.*
- **SP6.3 Unsupported parameters are flagged, not printed.** When a fit's information matrix is singular or ill-conditioned (e.g. flat 5PL *bg* trenches or severely correlated parameters, |*r*| > 0.99, a CurveBook threshold), CurveBook MUST mark unidentifiable parameters as ambiguous/unstable and omit invalid CIs rather than returning silent wrong fits or inflated SEs (Gottschalk & Dunn, 2005; Ritz et al., 2015, p. 6; Motulsky & Christopoulos, 2004, Ch. 6), and SHOULD flag 4PL fits whose plateaus lack sufficient concentrations beyond the bend points (`SPA24`; Sebaugh, 2011). *Check: review.*
- **SP6.4 Compare curves by comparing models, and normalize only for display.** Comparing curves or testing a parameter against a constant (e.g. Hill slope = 1) MUST use nested/global model comparisons (Extra-SS *F* test, likelihood-ratio test, AICc, or direct parameter contrasts / relative potency with CIs), never eyeballing curves, *t* tests on asymptotic SEs, or two-way ANOVA that ignores *X* order (Ritz et al., 2015, pp. 8–10; Motulsky & Christopoulos, 2004, Ch. 26–28, 36). Normalizing a dose–response curve relative to control (dose 0) SHOULD be computed from the fitted model for display rather than modifying raw data before fitting (`SPA18`, `SP5.1`; Ritz et al., 2015, p. 11). *Check: review.*
- **SP6.5 Fit raw data, not linearizing transforms or smoothed curves.** *Provisional (§5).* CurveBook SHOULD NOT fit nonlinear model parameters from linearizing transforms (Lineweaver–Burk, Scatchard, Eadie–Hofstee, linear Schild plots) or pre-smoothed data (`SPA22`); linearizing plots are display-only. Normalized values outside 0–100 % SHOULD NOT be deleted, and empirical `1/SD²` weighting SHOULD NOT be used with few replicates (Motulsky & Christopoulos, 2004, Ch. 2–4, 13–15, 43). *Check: review.*
- **SP6.6 Honest diagnostics and model comparison.** *Provisional (§5), except the robust-fit clause.* Nonlinear fit quality SHOULD NOT be judged or compared by *R*² alone (`SPA23`); pair with residual SD (*s*<sub>*y·x*</sub>), residual plots, runs test, and parameter correlations. Model comparisons (Extra-SS *F* or small-sample AICc) SHOULD use the exact same data, *Y* scale, and weighting scheme; pure robust fits MUST NOT be used to compare models, because each model weights points differently (Motulsky & Brown, 2006, p. 7). Choose one method before seeing results (`SP3.2`), and never use "statistically significant" or "reject" in AICc wording—report ΔAICc, Akaike weights, and evidence ratios (Motulsky & Christopoulos, 2004, Ch. 4–6, 21–24). *Check: review.*
- **SP6.7 Dose 0 stays at zero.** When dose 0 is present, estimation MUST keep it at exact 0—never silently adding an arbitrary constant (`SPA21`)—and log-axis plots SHOULD show it via a broken axis (Ritz et al., 2015, pp. 5, 11). *Check: review.*
- **SP6.8 Intervals fit the data's scarcity.** CurveBook SHOULD prefer profile-likelihood / *F*-test contour or bootstrap CIs over asymptotic Wald CIs when data are scarce or intervals are asymmetric or unbounded, and SHOULD distinguish 95 % confidence bands (mean curve) from 95 % prediction bands (future observations) (Motulsky & Christopoulos, 2004, Ch. 4–6, 16–20). Robust nonlinear fits SHOULD still report parameter uncertainty rather than omitting SEs (Ritz et al., 2015, p. 7). *Check: review (`SPD10`).*

**Costs.** Fit results are longer than a bare list of best-fit values, and honest ambiguity flags refuse to print numbers when a plateau is missing.
**Today.** `crates/fit` already supports `LogEC50` and linear `EC50` models, `absolute_ic50_4pl`, parallel potency fold-shift, Extra-SS *F*/LRT/AICc comparisons, midpoint extrapolation notices, and `Ambiguous` flagging with omitted CIs; `SPD4` (ROUT all-points fit) and `SPD10` (SEs in pure Robust mode) remain open.

### SP7 One study is one study

**Position.** Results are presented as evidence from one experiment, not settled facts. Independent experiments reported together are the replicates of one study, not separate studies: the pooled estimate summarizes the runs observed under that protocol, and generalizing to other settings requires evidence from those settings (decision 13). CurveBook states what each number means, what a result cannot show, and when small samples make estimates fragile.

- **SP7.1 *P* values, q values, S-values, and intervals are described correctly.** Explanations MUST define a *P* value as the probability of a result at least as extreme if the null and model assumptions hold—never as the probability the null is true, the probability chance produced the result, or 1 − *P* as replication probability; q values MUST NOT be described as the false-positive probability of a single test, and S-values MUST be described as refutational information against the hypothesis and model assumptions, never as support for a hypothesis (Krzywinski & Altman, 2013c, 2014b; Wasserstein et al., 2019; Gigerenzer, 2018; Rafi & Greenland, 2020). Confidence intervals MUST be described via compatibility / long-run coverage, never as a 95 % chance of containing the true value or capturing a replication mean, and explanations SHOULD discuss both ends (Krzywinski & Altman, 2013b, 2013c; Greenland et al., 2016; Wasserstein et al., 2019, §3.3.2; Rafi & Greenland, 2020). *Check: review; user guide already follows this.*
- **SP7.2 Statistical significance is not importance or proof.** CurveBook MUST NOT present a significant result as proof or practical importance, or a non-significant result as unimportant or evidence of no effect (Gelman & Stern, 2006; Krzywinski & Altman, 2013c; Gigerenzer, 2018). *Check: review.*
- **SP7.3 Assumption checks are described correctly.** A non-rejecting assumption test MUST NOT be presented (in wording or status) as confirming the assumption; explanations SHOULD note low power at small *n* and sensitivity to trivial departures at large *n* (Rochon et al., 2012; Christopoulos, 1998). *Check: review (`SPD3`).*
- **SP7.4 Letter displays say what the letters mean.** Any compact letter display MUST state, next to the letters or in the methods report, that means sharing at least one letter are not significantly different, naming the test and α. Wording MUST NOT imply that differing letter sets (`ab` vs `bc`) mean a difference or that a shared letter proves equality (Piepho, 2018). *Check: review (`SPD6`).*
- **SP7.5 Small samples and unreachable significance are noted.** When an uncertainty rests on *n* ≤ 5 observations, the result's **details** (not an alert on every result, per `SP10`) SHOULD note that the uncertainty is unstable and significant small-sample estimates tend to overstate effects (Krzywinski & Altman, 2013b; Gelman & Carlin, 2014). When a test's smallest attainable *P* value at its sample size (after multiplicity correction) exceeds α, the result SHOULD say significance could not be reached (Krzywinski & Altman, 2014c). *Check: planned.*

**Costs.** Generated prose is more hedged than some users would like.
**Today.** The small-sample details line (`n ≤ 5`) is planned (`SP7.5`).

### SP8 Every result is a record

**Position.** Every result can be reproduced exactly from the saved project, and anyone can follow how it was produced.

- **SP8.1 Results say what ran.** Results and methods reports MUST state the method that actually executed—including fallbacks, approximations, exclusions, corrections, and settings—and SHOULD state the experimental unit and target estimand when the user has named them in a design question (`SP3`); where the user has not, the methods report SHOULD say the unit was not specified rather than assume one. Exact reproducibility MUST hold both when **reopening** saved output and when **rerunning** an unchanged analysis on the same data (virtues V1, V4; `pitfalls.md` #10; `AGENTS.md` `D1`). *Check: review (`SPD11`).*
- **SP8.2 The reference distribution is stated.** When an approximation replaces an exact reference distribution (e.g. normal in place of *t*), the result and methods report MUST say so (Krzywinski & Altman, 2013c). *Check: review.*
- **SP8.3 Assumptions—checked and uncheckable—are recorded.** Each test result SHOULD record in its details and methods report (not as a repetitive result-sheet alert, per `SP10`) the null hypothesis and the assumptions that support the reported interpretation (for example, which distributional assumptions give a rank test a location-shift vs. equal-distributions reading, documented per test in the analysis reference; Fay & Proschan, 2010), together with the assumptions the data cannot check: independence (whether each experimental unit was randomised and treated on its own, and could not influence the others), representative sampling, whether replicates capture the relevant variation, and for time-to-event studies the extent of follow-up (median follow-up and number at risk) alongside non-informative censoring (Krzywinski & Altman, 2013a, 2013c, 2014c; Delacre et al., 2017; Benjamini et al., 2021; Cumming et al., 2007; Lazic et al., 2018; Pocock et al., 2002). *Check: planned (`SPD2`).*
- **SP8.4 Multiplicity is stated, and every comparison in a family is reported.** CurveBook defaults to family-wise error control for a set of follow-up comparisons because readers often interpret the results together, and the adjustment limits the chance of making even one false-positive claim in that set (Bender & Lange, 2001, §3; decision 12). The family should follow the scientific question (e.g. treatments vs. control via Dunnett rather than all pairs; Bender & Lange, 2001, §3, §5.1). Post-hoc defaults are Games–Howell for Welch ANOVA (noting its FWER control is approximate, especially with tiny unequal groups such as *n* < 6; Games & Howell, 1976), Tukey all-pairs / Dunnett vs-control for ordinary ANOVA, and Holm for general families, with unadjusted (`None`, clearly labelled—reflecting the power cost of routine adjustment; Rothman, 1990) and FDR (*q* values) one choice away (partial pooling under hierarchical models is a separate modelling trade-off outside `SP9`; Gelman et al., 2009). Multi-comparison results MUST state the family and its size, the correction (or none) and error rate controlled (per-comparison, FWER, or FDR), and whether each *P* value and interval is adjusted; FDR-adjusted values MUST be labelled q values (or FDR-adjusted), and unadjusted results SHOULD state the expected false-positive count under the universal null (Bender & Lange, 2001; Rothman, 1990; Krzywinski & Altman, 2014b). Results MUST report every comparison in the family and MUST NOT offer a result view hiding non-significant ones (Gelman & Loken, 2013). *Check: review.*
- **SP8.5 Optional pre-specified / exploratory tag.** Users MAY tag an analysis as Pre-specified or Exploratory (unset by default); when set, the tag flows into the result and methods report to document how the result was reached. Exploratory analyses still show exact *P* values, clearly labelled as exploratory—neither the tag nor a multiplicity correction restores confirmatory calibration (Gelman & Loken, 2013; Bender & Lange, 2001; Gigerenzer, 2018; Steegen et al., 2016). *Check: planned.*

**Costs.** None worth naming; this is the floor.
**Today.** Several analyses already label q values; `SPD2` tracks uncheckable assumptions.

### SP9 Frequentist, with Bayesian complements

**Position.** CurveBook is a frequentist program. It does not fit Bayesian models or elicit priors, and offers Bayesian quantities only as deterministic complements to the *P* value—never as replacements.

- No prior elicitation, posterior sampling, or Bayesian model fitting: users cannot be expected to defend custom priors (which can yield widely different posteriors from identical data; Rafi & Greenland, 2020), silent defaults would be hidden opinions (§1.2), and sampled output conflicts with `D1` deterministic verification.
- A Bayesian complement is offered only if it uses a published default prior, has a closed-form or deterministic answer verifiable against an oracle, and answers a question the *P* value cannot (such as evidence for "no difference"). It MUST show its prior and be labelled as a complement.
- Nested, unbalanced, or multi-level designs use REML mixed models with small-sample (Kenward–Roger) degrees of freedom, not Bayesian fitting: with few units, uncorrected likelihood intervals are too short, and Bayesian results move with the prior placed on between-unit variance (McNeish & Stapleton, 2016). For balanced crossed runs at *n* = 3–6, fixed-block / run-level contrasts (`SP3.1`, decision 13) are preferred over a mixed-model default because between-run variance is poorly estimated at that size and a random intercept alone accounts only for baseline shifts, not variation in the treatment effect across runs. Partial pooling of treatment groups in place of multiplicity correction is out of scope: small lab designs with deliberately chosen treatments cannot estimate between-treatment variance reliably.

**Costs.** Users wanting posteriors or informative priors need other software.
**Today.** Two-group tests report a default JZS Bayes factor (`r = √2/2`) with a footnote citing its prior; nested tests default to REML with Kenward–Roger degrees of freedom (Satterthwaite selectable) and flag zero variance estimates; BIC in regression is a model-selection criterion, not Bayesian inference.

### SP10 Explain once, then get out of the way

**Position.** CurveBook's users are capable scientists who know their experiments better than software does. CurveBook surfaces what they may want to act on—once and briefly—and otherwise stays quiet. When in doubt, put it in the details rather than interrupting the result sheet.

- **Few notes, each worth reading.** A result-sheet note appears only when it could change what the user does. Universal caveats (small *n* under `SP7.5`, uncheckable assumptions under `SP8.3`) belong in the details drawer, documentation, or methods report—never as a banner on every result.
- **Every note offers something.** One plain sentence naming what was noticed and what the user can do (e.g. *"The control's own variation isn't in this test. Comparing with the control directly would include it."*), with details one click away. A note prompted by an assumption check states the consequence but names no replacement (`SP3.3`).
- **Non-blocking and non-lecturing.** Notes never block or require confirmation, stay dismissed once dismissed, and treat user choices (Student's *t*, SD bars, stars) as deliberate—no "you should", no "be careful", no exclamation marks.
- **Reasons on demand; quick setup.** "Why this default?" provides the rationale and a reviewer-ready sentence. Design questions (`SP3`) are pre-filled from the table, skippable, and remembered.

**Costs.** Some things a statistician would mention go unsaid—the right trade, because a note shown on every result is read on none.
**Today.** Existing notes and warnings have not yet been audited against `SP10` (grounds: [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)).

### SP11 Plan with a design analysis, not only power

**Position.** Power says how likely a study is to reach significance. CurveBook also says what a significant result from that design would be worth: how likely its sign is wrong (Type S error), and how much it would overstate the effect (exaggeration ratio).

- **SP11.1 Power describes a design, not a result.** CurveBook MUST NOT compute power, Type S error, or exaggeration from a result's own observed effect, nor present post-hoc power or detectable effect as evidence for the null (Greenland et al., 2016; Hoenig & Heisey, 2001). Power-tool explanations SHOULD state they are for planning and point finished studies to CIs or equivalence tests. Planning SHOULD also report Type S error rate and exaggeration ratio for a user-supplied external effect size (`R26.15`; Gelman & Carlin, 2014)—for example, at *n* = 4 per group and a true difference of 1 SD, power is under 20 % and significant estimates overstate the difference more than twofold on average. The same design analysis MAY be run post-data only with an effect size from outside the study. CurveBook does not shrink estimates to correct exaggeration (`SP9`). *Check: review (`SPD8`, `R26.15`).*

**Costs.** Design analysis requires a plausible effect size from outside the data, which is the user's to supply. Gelman & Carlin offer it as a demonstration rather than for routine use, so CurveBook puts it in planning rather than on every result.
**Today.** Power tools are prospective only (`SPD8` notes the ambiguous "Achieved power" label); Type S and exaggeration are planned in `R26.15`.

---

## 4. Deliberate concessions and end-to-end workflow

Being opinionated does not mean refusing what scientists need for papers. These stay by choice, each opt-in or clearly labelled, and never replacing the estimate:
- ***P* values:** shown as exact numbers—a legitimate summary when properly interpreted (Benjamini et al., 2021).
- **Significance stars, letter displays, and brackets:** available, off by default, labelled with test and α (`SP7.4`); CurveBook's own generated prose never declares scientific conclusions "significant" or "not significant" (test-derived displays such as compact letter displays may use the phrase strictly when defining what the display encodes).
- **Student's *t* test, ordinary ANOVA, SD and SEM bars:** one choice away, named for what they assume or show.
- **Multiple-comparison corrections:** FWER defaults for post-hoc families (`SP8.4`); unadjusted (labelled) and FDR (*q* values) one choice away.

| Step | What CurveBook does | Positions |
|---|---|---|
| **Design** | Asks how the experiment was done (paired, blocked, repeated, replicates vs units, category vs dose), pre-filled and skippable; when planning, shows what a significant result from the design would be worth. | `SP3`, `SP10`, `SP11` |
| **Enter** | Preserves raw values; records every exclusion and transformation as the user's act. | `SP5`, `SP8` |
| **Look** | Draws points first; flags unusual values as candidates, not errors. | `SP2`, `SP5` |
| **Analyse** | Runs the design-appropriate method with recommended defaults and labelled familiar alternatives. | `SP3`, `SP4`, `SP6` |
| **Read** | Leads with effect and CI in raw units; explains *P* values accurately; keeps universal caveats in details. | `SP1`, `SP7`, `SP10` |
| **Show** | Draws points with an honest summary; labels every bar and letter. | `SP2`, §4 |
| **Report** | Generates a paste-ready methods report of what actually ran. | `SP8` |

---

## 5. Resolved decisions (1–14)

All 14 design questions raised during drafting are resolved below (numbering preserved for [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md) locators). Provenance note: `SP6.5`, `SP6.6`, `SPA22`, and `SPA23` rest in part on a structured chapter summary of Motulsky & Christopoulos (2004), remain provisional, and stay `SHOULD` until verified against printed passages or primary papers (e.g. Spiess & Neumeyer, 2010; Wagenmakers & Farrell, 2004).

| # | Question | Decision | Where |
|---|---|---|---|
| 1 | Familiar or recommended defaults | Recommended by default (Welch's *t* & Welch's ANOVA); familiar one click away and labelled | `SP4` |
| 2 | Reporting or guiding on failed assumptions | State the concrete statistical consequence for this result without naming a replacement test; guidance from the design may name a method (`SP3.3`, `SP3.4`) | `SP3.3` |
| 3 | Outlier tools | Flag only; removal is always a separate, recorded user act | `SP5` |
| 4 | Stability (V7) scope | Focused one-step sensitivity comparisons (exclusions under `SP5.4` or one user-chosen alternative under `R26.12`), showing estimates and intervals; no full combinatorial multiverses | `SP5.4` |
| 5 | Significance-derived displays | Opt-in and labelled; CurveBook's own generated prose never says "significant" | §4, `SP7.4` |
| 6 | Multiplicity default | FWER by default for post-hoc families (Games–Howell, Tukey/Dunnett, Holm); unadjusted (labelled) and FDR one click away | `SP8.4` |
| 7 | Rounding convention (`SP1.6`) | SE-driven (2 sig digits on SE; CI matches estimate; fallback 3 sig digits); *P* values 2 decimals ≥ 0.10, 3 decimals in `[0.001, 0.10)`, 4 decimals in `[0.0001, 0.001)`, `< 0.0001` below | `SP1.6` |
| 8 | Default error bar | 95 % CI over points for new graphs; at *n* ≤ 3 (presentation threshold), points + mean/median mark only (never overrides explicit user choice or saved figures) | `SP2` |
| 9 | Small-sample threshold | Drop error bars at *n* ≤ 3; note unstable uncertainty in details at *n* ≤ 5 | `SP2`, `SP7.5` |
| 10 | Pre-specified vs exploratory | Optional tag (unset by default) carried into the methods report; still show exact *P* values for exploratory work, clearly labelled | `SP8.5` |
| 11 | Welch's tests at small *n* | Keep Welch's *t* and Welch's ANOVA defaults with separate citations (Zimmerman, 2004; Fay & Proschan, 2010; Mendeş & Akkartal, 2010; Delacre et al., 2017, 2019); add a one-line Details note at *n* ≤ 5 on imprecise variances and skew sensitivity without switching methods | `SP4`, `SP7.5` |
| 12 | Stated reason for FWER default | Default to FWER because follow-up sets are interpreted together and FWER limits the chance of even one false-positive claim (Bender & Lange, 2001); match the family to the question, describe Games–Howell's control as approximate at small *n* (Games & Howell, 1976), and keep Rothman (1990) and Gelman et al. (2009) as explicit trade-offs | `SP8.4`, `SP4.1` |
| 13 | Combining independent experiments | Let the unit of assignment decide: crossed runs with technical wells → one summary value per run × condition, blocked by run (paired / randomized-block, showing individual run contrasts); independently assigned units within runs → retain units and block by run; nested runs/units → one value per unit or REML + Kenward–Roger (used for unbalanced/multi-level designs, not default for *n* = 3–6 balanced runs; McNeish & Stapleton, 2016); never pool technical wells (`SPA6`). Combined runs are replicates of one study under that protocol (`SP7`) | `SP3.1`, `SP7`, `SP9` |
| 14 | Welch-only ANOVA vs. Brown–Forsythe + Welch | Default to a single primary omnibus test (`WelchAnova`) to avoid presenting two competing *P* values for the same null (Delacre et al., 2019); keep `BrownForsytheAndWelch` for saved analyses and explicit comparison, naming the primary test and treating the other as a sensitivity check | `SP4` |

---

## 6. Where the rules live today

Until this philosophy is adopted, binding rules live here:

| Where | What it says | Virtues |
|---|---|---|
| [`AGENTS.md`](../AGENTS.md#1-hard-rules-must) `D1` | Every routine cites a source, tests edge cases, and validates against an independent oracle. | V2, V3, V4 |
| [`statistics-implementation.md`](implementation/statistics-implementation.md#6-plain-language-analysis-checklists--verification-standard) | Method inventory and diagnostics-only checklist (`R9.7`): reports checks, never prescribes switches or exclusions. | V1, V4, V6 |
| [`pitfalls.md` #10](pitfalls.md#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) | Methods reports describe what actually ran; one-sided directions are chosen in advance. | V1, V3 |
| [`interface-design.md` I6.10](interface-design.md#6-micro-copy-and-labels) & [`file-formats.md`](file-formats.md) | Exact *P* values by default; significance stars are opt-in (`show_significance_stars`). | Gelman & Stern |
| [`interpreting-results.md`](reference/interpreting-results.md) | User guide on *P* values, CIs, S-values, and equivalence testing (TOST). | V1, Gelman & Stern |
| [`verification.html`](verification.html) | Public page on NIST benchmarks and R oracles. | V1, V3 |

---

## 7. Deviations

Known gaps between requirements above and current code (not yet exhaustively audited):

| ID | Requirement | Gap |
|---|---|---|
| `SPD1` | `SP1.6` | Displayed digits are a fixed per-analysis setting, not derived from each estimate's uncertainty. |
| `SPD2` | `SP8.3` | No analysis checklist or details drawer lists uncheckable assumptions (independence, sampling), apart from a note on AUC standard errors. |
| `SPD3` | `SP7.3` | Normality and two-group variance checks show a `Pass` status when they do not reject, even though their text notes non-rejection does not prove the assumption (`crates/stats/src/two_group/sheet.rs`, `crates/stats/src/regression.rs`). |
| `SPD4` | `SP5.4` | Nonlinear regression's ROUT `Eliminate` option refits without flagged points and states so, but does not show the all-points fit alongside (`crates/fit/src/result.rs`; curve fitting is pinned). |
| `SPD5` | `SP3.4` | Student's *t* checklist marks "Homogeneity of variances" `Violated` when an *F* or Levene test rejects, inviting data-driven test switching (`crates/stats/src/two_group/sheet.rs`). |
| `SPD6` | `SP7.4` | No generated caption, legend, or methods-report sentence explains compact letter displays; the glossary defines them without naming test or α (`crates/chart/src/column_grouped/brackets_cld.rs`, `docs/reference/glossary.md`). |
| `SPD7` | `SP1.1` | Paired two-group results show Cohen's *d*<sub>z</sub> without an interval (Hedges' *g*<sub>z</sub> has one); one-way ANOVA shows ω² and Cohen's *f* without intervals. |
| `SPD8` | `SP11.1` | Power tools label the power at the rounded-up integer sample size "Achieved power", a phrase commonly used for post-hoc power. |
| `SPD9` | `SP3.5` | Enabling the equivalence test in the two-group dialog fills in bounds of −0.5 to +0.5 in the data's units (`EquivalenceSpec::default`), and the methods report has no place for the reason the bounds were chosen. |
| `SPD10` | `SP6.8` | Pure Robust nonlinear fitting (`FitMethod::RobustCauchy`) suppresses parameter SEs and CIs (`InferenceAvailability::NotApplicableInRobustMode`) rather than reporting information-type or bootstrap uncertainty. |
| `SPD11` | `SP8.1` | No analysis asks for or stores the experimental unit or target estimand, so results and methods reports cannot state them; nested tables imply a unit only through their "biological unit" subcolumns. |
| `SPD12` | `SP3.2` | ROC curve analysis (`crates/stats/src/roc.rs`) always reports the data-driven `"Optimal cutoff (Youden J)"` and its in-sample sensitivity and specificity in the main summary, with no pre-specified cutpoint option and no exploratory/optimism-bias note. |

---

## 8. References

- **Aguinis, H., Gottfredson, R. K. & Joo, H. (2013).** Best-practice recommendations for defining, identifying, and handling outliers. *Organizational Research Methods* **16**(2), 270–301. <https://doi.org/10.1177/1094428112470848>
- **Altman, D. G. & Royston, P. (2006).** The cost of dichotomising continuous variables. *BMJ* **332**(7549), 1080. <https://doi.org/10.1136/bmj.332.7549.1080>
- **Baguley, T. (2009).** Standardized or simple effect size: What should be reported? *British Journal of Psychology* **100**, 603–617. <https://doi.org/10.1348/000712608X377117>
- **Bender, R. & Lange, S. (2001).** Adjusting for multiple testing—when and how? *Journal of Clinical Epidemiology* **54**(4), 343–349. <https://doi.org/10.1016/S0895-4356(00)00314-0>
- **Benjamini, Y., De Veaux, R. D., Efron, B., Evans, S., Glickman, M., Graubard, B. I., He, X., Meng, X.-L., Reid, N., Stigler, S. M., Vardeman, S. B., Wikle, C. K., Wright, T., Young, L. J. & Kafadar, K. (2021).** The ASA president's task force statement on statistical significance and replicability. *Annals of Applied Statistics* **15**(3), 1084–1085. <https://doi.org/10.1214/21-AOAS1501>
- **Christopoulos, A. (1998).** Assessing the distribution of parameters in models of ligand–receptor interaction: to log or not to log. *Trends in Pharmacological Sciences* **19**(9), 351–357. <https://doi.org/10.1016/S0165-6147(98)01240-1>
- **Cole, T. J. (2015).** Too many digits: the presentation of numerical data. *Archives of Disease in Childhood* **100**(7), 608–609. <https://doi.org/10.1136/archdischild-2014-307149>
- **Cumming, G., Fidler, F. & Vaux, D. L. (2007).** Error bars in experimental biology. *Journal of Cell Biology* **177**(1), 7–11. <https://doi.org/10.1083/jcb.200611141>
- **Curran-Everett, D. (2013).** Explorations in statistics: the analysis of ratios and normalized data. *Advances in Physiology Education* **37**(3), 213–219. <https://doi.org/10.1152/advan.00053.2013>
- **Delacre, M., Lakens, D. & Leys, C. (2017).** Why psychologists should by default use Welch's *t*-test instead of Student's *t*-test. *International Review of Social Psychology* **30**(1), 92–101. <https://doi.org/10.5334/irsp.82>
- **Delacre, M., Leys, C., Mora, Y. L. & Lakens, D. (2019).** Taking parametric assumptions seriously: arguments for the use of Welch's *F*-test instead of the classical *F*-test in one-way ANOVA. *International Review of Social Psychology* **32**(1), 13. <https://doi.org/10.5334/irsp.198>
- **Ewald, B. (2006).** Post hoc choice of cut points introduced bias to diagnostic research. *Journal of Clinical Epidemiology* **59**(8), 798–801. <https://doi.org/10.1016/j.jclinepi.2005.11.025>
- **Fay, M. P. & Proschan, M. A. (2010).** Wilcoxon–Mann–Whitney or *t*-test? On assumptions for hypothesis tests and multiple interpretations of decision rules. *Statistics Surveys* **4**, 1–39. <https://doi.org/10.1214/09-SS051>
- **Games, P. A. & Howell, J. F. (1976).** Pairwise multiple comparison procedures with unequal *N*'s and/or variances: A Monte Carlo study. *Journal of Educational Statistics* **1**(2), 113–125. <https://doi.org/10.3102/10769986001002113>
- **Gelman, A. & Carlin, J. (2014).** Beyond power calculations: assessing Type S (sign) and Type M (magnitude) errors. *Perspectives on Psychological Science* **9**(6), 641–651. <https://doi.org/10.1177/1745691614551642>
- **Gelman, A. & Hennig, C. (2017).** Beyond subjective and objective in statistics (with discussion). *Journal of the Royal Statistical Society: Series A (Statistics in Society)* **180**(4), 967–1033. <https://doi.org/10.1111/rssa.12276>
- **Gelman, A., Hill, J. & Yajima, M. (2009).** Why we (usually) don't have to worry about multiple comparisons. Preprint, arXiv:0907.2478v1, 13 July 2009. <https://arxiv.org/abs/0907.2478v1>. Published as: Gelman, A., Hill, J. & Yajima, M. (2012). *Journal of Research on Educational Effectiveness* **5**(2), 189–211. <https://doi.org/10.1080/19345747.2011.618213>
- **Gelman, A. & Loken, E. (2013).** The garden of forking paths: Why multiple comparisons can be a problem, even when there is no "fishing expedition" or "p-hacking" and the research hypothesis was posited ahead of time. Unpublished manuscript, Department of Statistics, Columbia University, 14 November 2013. Shorter published version: Gelman, A. & Loken, E. (2014). *American Scientist* **102**(6), 460. <https://doi.org/10.1511/2014.111.460>
- **Gelman, A. & Stern, H. (2006).** The difference between "significant" and "not significant" is not itself statistically significant. *The American Statistician* **60**(4), 328–331. <https://doi.org/10.1198/000313006X152649>
- **Gigerenzer, G. (2018).** Statistical rituals: The replication delusion and how we got there. *Advances in Methods and Practices in Psychological Science* **1**(2), 198–218. <https://doi.org/10.1177/2515245918771329>
- **Gottschalk, P. G. & Dunn, J. R. (2005).** The five-parameter logistic: A characterization and comparison with the four-parameter logistic. *Analytical Biochemistry* **343**(1), 54–65. <https://doi.org/10.1016/j.ab.2005.04.035>
- **Greenland, S., Senn, S. J., Rothman, K. J., Carlin, J. B., Poole, C., Goodman, S. N. & Altman, D. G. (2016).** Statistical tests, *P* values, confidence intervals, and power: a guide to misinterpretations. *European Journal of Epidemiology* **31**, 337–350. <https://doi.org/10.1007/s10654-016-0149-3>
- **Helsel, D. R. (2006).** Fabricating data: How substituting values for nondetects can ruin results, and what can be done about it. *Chemosphere* **65**(11), 2434–2439. <https://doi.org/10.1016/j.chemosphere.2006.04.051>
- **Ho, J., Tumkaya, T., Aryal, S., Choi, H. & Claridge-Chang, A. (2019).** Moving beyond *P* values: data analysis with estimation graphics. *Nature Methods* **16**, 565–566. <https://doi.org/10.1038/s41592-019-0470-3>
- **Hoenig, J. M. & Heisey, D. M. (2001).** The abuse of power: the pervasive fallacy of power calculations for data analysis. *The American Statistician* **55**(1), 19–24. <https://doi.org/10.1198/000313001300339897>
- **Krzywinski, M. & Altman, N. (2013a).** Importance of being uncertain. *Nature Methods* **10**(9), 809–810. <https://doi.org/10.1038/nmeth.2613>
- **Krzywinski, M. & Altman, N. (2013b).** Error bars. *Nature Methods* **10**(10), 921–922. <https://doi.org/10.1038/nmeth.2659>
- **Krzywinski, M. & Altman, N. (2013c).** Significance, *P* values and *t*-tests. *Nature Methods* **10**(11), 1041–1042. <https://doi.org/10.1038/nmeth.2698>
- **Krzywinski, M. & Altman, N. (2014a).** Comparing samples—part I. *Nature Methods* **11**(3), 215–216. <https://doi.org/10.1038/nmeth.2858>
- **Krzywinski, M. & Altman, N. (2014b).** Comparing samples—part II. *Nature Methods* **11**(4), 355–356. <https://doi.org/10.1038/nmeth.2900>
- **Krzywinski, M. & Altman, N. (2014c).** Nonparametric tests. *Nature Methods* **11**(5), 467–468. <https://doi.org/10.1038/nmeth.2937>
- **Krzywinski, M. & Altman, N. (2014d).** Analysis of variance and blocking. *Nature Methods* **11**(7), 699–700. <https://doi.org/10.1038/nmeth.3005>
- **Lakens, D. (2013).** Calculating and reporting effect sizes to facilitate cumulative science: a practical primer for *t*-tests and ANOVAs. *Frontiers in Psychology* **4**, 863. <https://doi.org/10.3389/fpsyg.2013.00863>
- **Lakens, D., Scheel, A. M. & Isager, P. M. (2018).** Equivalence testing for psychological research: A tutorial. *Advances in Methods and Practices in Psychological Science* **1**(2), 259–269. <https://doi.org/10.1177/2515245918770963>
- **Lazic, S. E., Clarke-Williams, C. J. & Munafò, M. R. (2018).** What exactly is 'N' in cell culture and animal experiments? *PLoS Biology* **16**(4), e2005282. <https://doi.org/10.1371/journal.pbio.2005282>
- **Lew, M. (2007).** Good statistical practice in pharmacology: Problem 2. *British Journal of Pharmacology* **152**(3), 299–303. <https://doi.org/10.1038/sj.bjp.0707372>
- **Lord, S. J., Velle, K. B., Mullins, R. D. & Fritz-Laylin, L. K. (2020).** SuperPlots: Communicating reproducibility and variability in cell biology. *Journal of Cell Biology* **219**(6), e202001064. <https://doi.org/10.1083/jcb.202001064>
- **Matthews, J. N. S., Altman, D. G., Campbell, M. J. & Royston, P. (1990).** Analysis of serial measurements in medical research. *BMJ* **300**(6719), 230–235. <https://doi.org/10.1136/bmj.300.6719.230>
- **McNeish, D. & Stapleton, L. M. (2016).** Modeling clustered data with very few clusters. *Multivariate Behavioral Research* **51**(4), 495–518. <https://doi.org/10.1080/00273171.2016.1167008>
- **Mendeş, M. & Akkartal, E. (2010).** Comparison of ANOVA *F* and WELCH tests with their respective permutation versions in terms of Type I error rates and test power. *Kafkas Üniversitesi Veteriner Fakültesi Dergisi* **16**(5), 711–716. <https://doi.org/10.9775/kvfd.2009.1507>
- **Motulsky, H. J. & Brown, R. E. (2006).** Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* **7**, 123. <https://doi.org/10.1186/1471-2105-7-123>
- **Motulsky, H. & Christopoulos, A. (2004).** *Fitting Models to Biological Data Using Linear and Nonlinear Regression: A Practical Guide to Curve Fitting*. Oxford University Press.
- **Percie du Sert, N., Hurst, V., Ahluwalia, A., Alam, S., Avey, M. T., Baker, M., et al. (2020).** The ARRIVE guidelines 2.0: Updated guidelines for reporting animal research. *PLoS Biology* **18**(7), e3000410. <https://doi.org/10.1371/journal.pbio.3000410>
- **Piepho, H.-P. (2018).** Letters in mean comparisons: what they do and don't mean. *Agronomy Journal* **110**(2), 431–434. <https://doi.org/10.2134/agronj2017.10.0580>
- **Pocock, S. J., Clayton, T. C. & Altman, D. G. (2002).** Survival plots of time-to-event outcomes in clinical trials: good practice and pitfalls. *The Lancet* **359**(9318), 1686–1689. <https://doi.org/10.1016/S0140-6736(02)08594-X>
- **Rafi, Z. & Greenland, S. (2020).** Semantic and cognitive tools to aid statistical science: replace confidence and significance by compatibility and surprise. *BMC Medical Research Methodology* **20**, 244. <https://doi.org/10.1186/s12874-020-01105-9>
- **Ritz, C., Baty, F., Streibig, J. C. & Gerhard, D. (2015).** Dose-response analysis using R. *PLoS ONE* **10**(12), e0146021. <https://doi.org/10.1371/journal.pone.0146021>
- **Rochon, J., Gondan, M. & Kieser, M. (2012).** To test or not to test: Preliminary assessment of normality when comparing two independent samples. *BMC Medical Research Methodology* **12**, 81. <https://doi.org/10.1186/1471-2288-12-81>
- **Rothman, K. J. (1990).** No adjustments are needed for multiple comparisons. *Epidemiology* **1**(1), 43–46. <https://pubmed.ncbi.nlm.nih.gov/2081237/>
- **Rouder, J. N., Speckman, P. L., Sun, D., Morey, R. D. & Iverson, G. (2009).** Bayesian *t* tests for accepting and rejecting the null hypothesis. *Psychonomic Bulletin & Review* **16**(2), 225–237. <https://doi.org/10.3758/PBR.16.2.225>
- **Royston, P. & Parmar, M. K. B. (2013).** Restricted mean survival time: an alternative to the hazard ratio for the design and analysis of randomized trials with a time-to-event outcome. *BMC Medical Research Methodology* **13**, 152. <https://doi.org/10.1186/1471-2288-13-152>
- **Sebaugh, J. L. (2011).** Guidelines for accurate EC50/IC50 estimation. *Pharmaceutical Statistics* **10**(2), 128–134. <https://doi.org/10.1002/pst.426>
- **Steegen, S., Tuerlinckx, F., Gelman, A. & Vanpaemel, W. (2016).** Increasing transparency through a multiverse analysis. *Perspectives on Psychological Science* **11**(5), 702–712. <https://doi.org/10.1177/1745691616658637>
- **Vaux, D. L. (2012).** Know when your numbers are significant. *Nature* **492**, 180–181. <https://doi.org/10.1038/492180a>
- **Wasserstein, R. L., Schirm, A. L. & Lazar, N. A. (2019).** Moving to a world beyond "*p* < 0.05". *The American Statistician* **73**(sup1), 1–19. <https://doi.org/10.1080/00031305.2019.1583913>
- **Weissgerber, T. L., Milic, N. M., Winham, S. J. & Garovic, V. D. (2015).** Beyond bar and line graphs: time for a new data presentation paradigm. *PLoS Biology* **13**(4), e1002128. <https://doi.org/10.1371/journal.pbio.1002128>
- **Zimmerman, D. W. (2004).** A note on preliminary tests of equality of variances. *British Journal of Mathematical and Statistical Psychology* **57**(1), 173–181. <https://doi.org/10.1348/000711004849222>
