# CurveBook Statistical Philosophy

> **Adopted internal specification.** These requirements guide statistical changes in CurveBook. [§5](#5-deviations) records gaps in current behaviour.

This document sets out how CurveBook should handle statistics: what it means by statistics, which choices it makes on purpose, and the checkable requirements that follow. It describes the intended behaviour. **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174 as in [`design-language.md`](design-language.md#how-to-read-this-spec). How figures are drawn belongs in [`figure-design.md`](figure-design.md), how the user experience is framed belongs in the adopted [Design Philosophy](design-philosophy.md) (with concrete behaviour in [`interface-design.md`](interface-design.md)), and implementation plans belong in [`ROADMAP.md`](ROADMAP.md). Source locators, maintenance and triage rules, the resolved decision log (decisions 1–18), and unplaced ideas live in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).

---

## 1. Vision and audience

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions. *(Shared framing with the adopted [Design Philosophy](design-philosophy.md#1-the-philosophy).)*

### 1.1 What statistics means here

For CurveBook, statistics is **learning from small, noisy experiments, honestly**. Start with the scientific question. Define the **target estimand** (the quantity or effect of interest), identify what contributes independent information, then choose a model whose assumptions fit the design. Where treatments are assigned, the **experimental unit** is the entity independently assigned and treated. Counting these units as independent assumes they do not influence each other (Lazic et al., 2018).

1. **Describing** what was measured: the raw values, their spread, and what is odd about them.
2. **Modelling & estimating** what the experiment tells us: fitting the design-matched model (comparison, randomized block ANOVA, regression, or dose–response curve) with checks that it fits, and reporting how big the effect is and how precisely it is known.
3. **Recording** every choice, assumption, exclusion, and fallback so the result can be reproduced and scrutinised.
4. **Judging** what the estimate means for the science—which is the scientist's job, not CurveBook's.

> **A concrete bench anchor (Lew, 2007).** Six independent days of a cell-culture assay test Control, Drug 1, and Drug 2 in three dishes each day (analysed assuming random allocation within each day). Here the *experimental unit* is the dish assigned within each day (not individual wells or cells), and the *estimand* is each drug's raw difference from Control averaged across days. Under this philosophy, CurveBook should plot the raw values connected by day (`SP2`), fit a randomized block model on the raw data rather than normalising Control to 100 % (`SP3.1`, `SPA18`), lead with the estimated differences and 95 % CIs (`SP1`), and generate a methods report naming the unit, estimand, design, and exact model that ran (`SP8`, `SPD11`).

### 1.2 Why defaults need a philosophy

Defaults shape which observations count, which effects are estimated and how uncertainty is calculated (Gelman & Hennig, 2017). CurveBook makes these choices visible, explains them and lets scientists choose alternatives.

Following the shared decision framing in [`design-philosophy.md` §2](design-philosophy.md#2-taking-a-position-and-showing-our-work), a choice belongs in this philosophy when it changes a scientific conclusion or obscures how a result was made, sorted by consequence and strength of grounds:

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** This is what the philosophy is for. | **Don't choose for them.** Show the options side by side, each labelled with what it assumes. |
| **Low consequence** | **Make it a rule** in the spec; no philosophy needed. | **Follow convention** and move on. |

A position must also pass one test: *could a reasonable, informed person choose the other way?* If not, it is correctness ("never lose data"), not a position. If they could and CurveBook chooses anyway, CurveBook owes its reason — and keeps defensible alternatives easy to reach.

### 1.3 Who we are designing for

CurveBook is built for experimental scientists—mostly in the life sciences—who work with **small groups** (often 3–10 per condition), run **lab designs** (treatments and controls, dose series, time courses, nested replicates, paired or blocked runs), need **figures and numbers for a paper** under time pressure, and are **not statisticians**. Advice written for large observational studies is translated, not copied: what matters at *n* = 4 differs from what matters at *n* = 4,000.

---

## 2. Foundations

Four principles ground these requirements.

- **Virtues, not "objectivity" (Gelman & Hennig, 2017).** Pressure to *appear* objective pushes researchers to hide decisions. CurveBook replaces it with seven virtues: **V1 Transparency** (stated reasons and recorded trail), **V2 Consensus** (cited methods; justified departures), **V3 Impartiality** (pre-specified choices; open code and oracles), **V4 Correspondence to reality** (diagnostics and reproduction), **V5 Multiple perspectives** (S-values and absolute survival summaries alongside the primary results), **V6 Context dependence** (reporting without choosing for the scientist), and **V7 Stability** (one-step sensitivity checks under `SP5.4`). *Core tension:* practitioner consensus favours familiar defaults; methods-literature consensus, read with V1 and V3, favours recommended ones (`SP4`).
- **Compare estimates, not significance (Gelman & Stern, 2006).** A move from "significant" to "not significant" is often not itself significant (e.g. 25 ± 10 vs 10 ± 10 gives a difference of 15 ± 14). Report the difference and its interval directly; grouping by significance misleads.
- **The garden of forking paths (Gelman & Loken, 2013).** Choosing exclusions, cutpoints or comparisons after seeing the outcomes can inflate false-positive rates even without deliberate searching. Multiplicity corrections cannot turn data-driven selection into confirmatory inference (Bender & Lange, 2001).
- **Beyond "*P* < 0.05" (Wasserstein et al., 2019; Benjamini et al., 2021).** *P* values remain legitimate tools when properly applied and read as continuous numbers rather than binary verdicts, and better tools added beside familiar ones are adopted faster than outright replacements.

Specific harmful practices CurveBook aims to make harder (`SPA1`–`SPA28`) are catalogued by stage in [Appendix A](#appendix-a-practices-curvebook-should-make-harder).

---

## 3. Positions and requirements

### SP1 Estimation first

**Position.** Results lead with the effect—a difference, ratio, slope, or fitted parameter—with its confidence interval and *n*, in the units measured (or as a back-transformed ratio on the log scale for positive multiplicative data). Standardised effects come second, and the *P* value comes after as a number.

- **SP1.1 Primary inferential estimates carry uncertainty.** A primary estimate offered for inference MUST be reported with appropriate uncertainty (such as a CI or SE) and an applicable *n*. This applies to result sheets, generated text, and plots that present the inferential estimate. A reported survival summary follows the same rule, and survival plots show the number at risk over time. When uncertainty is unavailable, state that alongside the estimate (Krzywinski & Altman, 2013a; Baguley, 2009; Pocock et al., 2002). *Check: planned audit (`SPD7`).*
- **SP1.2 Describing is not inferring.** Every spread quantity MUST be labelled as describing the data (SD, IQR, range) or the precision of an estimate (SEM, CI). Result labels and generated text MUST NOT use a bare "±" or "error" without naming which (Krzywinski & Altman, 2013a; [`figure-design.md`](figure-design.md) `F4.5`). *Check: review.*
- **SP1.3 Raw units lead; standardised effects complement.** Where an effect can be stated in the data's units (difference, slope, or fold change with back-transformed asymmetric interval), that estimate SHOULD lead, with standardised effect sizes (*d*<sub>s</sub>, Hedges' *g*<sub>s</sub>, *d*<sub>z</sub>, *g*<sub>av</sub>, Cliff's delta, η²<sub>G</sub>) after it; prefer bias-corrected Hedges' *g* at *n* < 20 (Lakens, 2013). Every standardised effect MUST name its standardiser via explicit subscripts (e.g. pooled SD vs SD of differences; η² vs η²<sub>p</sub> vs η²<sub>G</sub>), and CurveBook MUST NOT label effect sizes "small", "medium", or "large" (Baguley, 2009; Lakens, 2013). *Check: review (`SPD16`).*
- **SP1.4 Report the contrast itself.** When a result answers a question about a specific contrast, it MUST report the estimated contrast with its CI where valid, and its numeric *P* value if tested. A test of a global hypothesis reports that hypothesis and its result. Error-bar overlap MUST NOT be offered as evidence of a difference, and generated prose MUST NOT infer a difference because one comparison is significant and another is not (Gelman & Stern, 2006; Krzywinski & Altman, 2013b; Cumming et al., 2007). Estimation plots (Ho et al., 2019) live in [`figure-design.md`](figure-design.md). *Check: review.*
- **SP1.5 *P* values are shown as numbers.** Results MUST show each *P* value as a number (e.g. *P* = 0.08), never only as a threshold category ("*P* < 0.05", "ns"); values below the display floor appear as a bound (e.g. *P* < 0.0001), never as zero (Wasserstein et al., 2019; Cole, 2015; [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10`). *Check: review.*
- **SP1.6 Shown precision matches known precision.** Displayed digits SHOULD follow an estimate's uncertainty (SE-driven rounding: 2 significant digits on SE, CI matching the estimate's decimal places, fallback 3 significant digits when SE is unavailable; Cole, 2015). The *P*-value decimal schedule belongs to [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10`. Stored values, raw copies, and exports MUST keep full precision. *Check: `crates/doc/src/result/rounding.rs` & `crates/math/src/format.rs` (`SPD1` resolved).*
- **SP1.7 Survival effects come with an absolute measure.** In time-to-event analyses, a hazard ratio SHOULD be paired with an absolute time-scale measure (restricted mean survival time difference or median survival) with its CI, because a hazard ratio alone hides absolute benefit and loses its single-number meaning when proportional hazards fail (Royston & Parmar, 2013). *Check: review.*

*Trade-off:* Readers scanning for a quick "significant or not" read one line further.

---

### SP2 The data come first

**Position.** Graphs show the data, not just a summary. Summaries sit over the points, never in place of them.

- **SP2.1 Every observation is drawn.** Graphs of groups SHOULD draw every observation by default ([`figure-design.md`](figure-design.md) `F4.1`). *Check: review.*
- **SP2.2 New graphs default to individual points with a mean crossbar and 95 % CI.** For new column, grouped, and nested graphs, the default representation is individual points (deterministic beeswarm) with a mean crossbar and 95 % CI — without summary bars; contingency tables keep count bars and paired column tables keep before–after lines. At *n* ≤ 3 (a presentation threshold for the default view, not a statistical boundary), new group graphs show points with a mean or median crossbar and no error bar (Cumming et al., 2007; Weissgerber et al., 2015). This default never overrides an error bar the user chose or alters saved figures; full drawing rules belong in [`figure-design.md`](figure-design.md) `F4.1`. *Check: review.*
- **SP2.3 Nested data show the true *n*.** Nested data SHOULD distinguish measurements within an experimental unit from independent experimental units (SuperPlot-style view; Lord et al., 2020; Lazic et al., 2018). *Check: review (`SPD18`).*
- **SP2.4 Serial measurements show individual trajectories.** For serial measurements on the same subjects, graphs SHOULD show individual trajectories alongside or before group mean curves, because a mean curve can hide differing peak times and curve shapes (Matthews et al., 1990). *Check: review.*

*Trade-off:* Bar charts remain available for journals that expect them, but are not the default.

---

### SP3 The question and design guide the analysis

**Position.** The same experiment can answer several questions. The estimand determines the scale and contrast. The design determines which observations can be treated as independent. CurveBook never switches tests on the basis of a pretest of the same data.

- **SP3.1 The comparison matches the design.** Paired, repeated and blocked analyses MUST preserve the matching or blocking and report the contrast with its CI where valid. For paired means, use within-pair differences for an additive effect. For a ratio of geometric means of positive values, back-transform the mean within-pair log difference and its CI. CurveBook MUST NOT treat matched groups as independent, substitute a one-way ANOVA on percent of control or drop a block because its *P* value is large (Krzywinski & Altman, 2014a, 2014d; Lew, 2007). *Check: planned audit of paired analyses.*
- **SP3.2 Confirmatory choices precede the data; data-driven selection is labelled.** CurveBook MUST NOT itself derive a one-sided direction, test family, significance level, equivalence bounds, RMST time horizon, post-hoc time-split cutpoint, minimum-*P* cutpoint, or test choice from observed data, and keeps the user's pre-specified choices for confirmatory inference (virtues V3, V6; Gelman & Loken, 2013; Lakens et al., 2018; Altman & Royston, 2006). When observed outcomes or fit results guide the choice of a cutpoint (e.g. maximum Youden's *J*, Ewald, 2006) or which points, runs or matched pairs to include (`SP5.4`), CurveBook MUST record the selection, keep the unselected result one choice away where applicable, and label the resulting inference as exploratory or post-selection. *Check: review (`SPD12`).*
- **SP3.3 Report, don't prescribe.** Assumption checks MUST report what was tested and found, and MAY state the concrete statistical consequence for *this* result (e.g. "*P* values may be too small" or "intervals may be too narrow"); they MUST NOT recommend or name a replacement test, exclusion, or transformation (virtue V6; diagnostics-only checklist `R9.7`). This bar applies to guidance prompted by a check on the same data; guidance prompted by the design the user described (`SP3.4`) or by a recorded user act (`SP5.1`, `SP10`) MAY name a method. *Check: review.*
- **SP3.4 Guidance points to the design, not the data.** Analysis guidance SHOULD base method choice on the study design and external knowledge, never on a preliminary normality or variance test of the same data (Rochon et al., 2012; Delacre et al., 2017; Gelman & Loken, 2013):
  - **Ordered dose or time series** → curve fit or regression rather than all-pairwise tests (Piepho, 2018).
  - **Serial measurements on the same subjects over time** → pre-specified per-subject summary measures (AUC, peak, time to peak, growth slope) analysed at the subject level, or longitudinal models, rather than separate tests at each time point (Matthews et al., 1990).
  - **Continuous predictor** → regression on the measured scale rather than dichotomising into high/low groups (Altman & Royston, 2006).
  - **Covariate adjustment (weight, protein, baseline)** → ANCOVA rather than dividing *Y* by *X* (Curran-Everett, 2013).
  - **Blocked experimental runs** → retain the block on the chosen analysis scale, regardless of the block *P* value (Lew, 2007).
  *Check: review (`SPD5`).*
- **SP3.5 Equivalence bounds come from the question.** An equivalence test MUST use bounds the user set, and the result and methods report MUST state them with their units and, where given, their reason (e.g. the smallest change that would affect a treatment decision). The effect a study can detect need not be the smallest effect that matters. CurveBook MUST NOT prefill bounds as a default, and SHOULD NOT suggest them from fixed "small", "medium", or "large" effect sizes (Lakens et al., 2018). *Check: review (`SPD9`).*
- **SP3.6 Combining independent experiments follows the unit of assignment.** CurveBook uses the units, run assignments, and contrasts established by the scientist's table setup and analysis choices. It MUST preserve the unit of assignment, report what counts toward *n*, and identify which runs contributed to a pooled result. Technical measurements MUST NOT count as independent experimental units (`SPA6`). When each run contains every condition and the measurements within each run–condition combination are technical replicates, CurveBook defaults to one summary value per run and condition and estimates the contrast within runs, showing individual run contrasts alongside the pooled estimate and CI where available. When independently assigned units are measured within runs that contain multiple conditions, the default retains those units and accounts for the run. For nested designs, where different units or whole runs are assigned to different conditions, use one summary per experimental unit or a nested mixed model that represents the unit of assignment (`SP3.7`). When treatment is assigned to whole runs, each run counts as one experimental unit for that comparison (Lazic et al., 2018; Lord et al., 2020; Lew, 2007). *Check: planned (`R26.17`, `R33.18`).*
- **SP3.7 Mixed models use REML with small-sample inference.** When the design calls for a supported linear mixed model, CurveBook defaults to restricted maximum likelihood (REML) with Kenward–Roger inference where applicable. REML helps reduce small-sample bias in variance-component estimates, and Kenward–Roger adjusts fixed-effect inference for uncertainty in those estimates (McNeish & Stapleton, 2016). For a small, balanced set of crossed runs, the blocked comparison in `SP3.6` remains the default when the target is the average within-run contrast. CurveBook MUST report the method used and flag a singular fit or unreliable uncertainty estimates. The scientist decides whether to simplify the model. *Check: review.*

*Trade-off:* Setup asks for required design inputs only when the selected method needs them to run (`SP10.4`); users expecting a normality gate will not find one.

---

### SP4 Deliberate, transparent defaults; familiar methods stay beside them

**Position.** CurveBook owns its defaults as explicit statistical choices—not universal laws—and keeps familiar alternatives one choice away, named for what they assume.

- **SP4.1 Defaults state their reason.** Every statistical default (test, correction, interval, error bar, α, prior scale) SHOULD have a stated reason in documentation, including where supporting evidence has limits; convention alone is a weak reason (virtues V1, V2; Delacre et al., 2017; Benjamini et al., 2021).
- **SP4.2 Unpaired mean comparisons default to Welch's tests.** For new unpaired mean comparisons, CurveBook defaults to **Welch's *t* test** and **Welch's ANOVA** as the single primary omnibus test (Delacre et al., 2017, 2019; Zimmerman, 2004). This avoids assuming equal variances, avoids pretest switching (`SP3.4`), and avoids printing two competing omnibus *P* values for one null (`BrownForsytheAndWelch` remains available for saved projects and explicit sensitivity comparisons naming a primary test). Student's *t* and ordinary ANOVA stay one choice away, labelled as assuming equal variances. Because Welch's approximate reference distribution can still drift in tiny or skewed groups, any group with *n* ≤ 5 carries the shared small-sample details-drawer note (`SP7.5`; no method switch at that boundary). *Check: review (`SPD14`).*
- **SP4.3 Saved results never shift silently.** Changing a default applies only to new analyses; a saved project reopens with the method it ran and reports that method (`SP8.1`).
- **SP4.4 Repeated-measures ANOVA defaults to Greenhouse–Geisser sphericity correction.** For new classical repeated-measures one-way and factorial ANOVA analyses, CurveBook applies the Greenhouse–Geisser $\hat{\varepsilon}$ degrees-of-freedom adjustment by default rather than assuming sphericity or gating on a preliminary Mauchly sphericity test (Greenhouse & Geisser, 1959; Maxwell, Delaney, & Kelley, 2017; `SP3.4`). With two within-subject levels, sphericity holds automatically ($\hat{\varepsilon} = 1$); Huynh–Feldt, uncorrected spherical *F*-tests, and REML mixed-effects models remain one choice away, and saved analyses keep their stored setting (`SP4.3`). *Check: review.*

**What stays (deliberate concessions).** Being opinionated does not mean refusing what scientists need for papers. Each stays opt-in or clearly labelled, never replacing the estimate:
- ***P* values:** shown numerically, with approximations identified under `SP8.2` (`SP1.5`; Benjamini et al., 2021).
- **Significance stars, letter displays, and brackets:** off by default, labelled with test and α (`SP7.4`). CurveBook's own generated prose never declares scientific conclusions "significant" or "not significant" (test-derived displays such as compact letter displays may use the phrase strictly when defining what the display encodes).
- **Student's *t*, ordinary ANOVA, SD and SEM bars:** one choice away, named for what they assume or show.
- **Unadjusted and FDR multiplicity:** one choice away alongside FWER defaults (`SP8.4`).

*Trade-off:* Numbers may differ slightly from older software; CurveBook provides a one-sentence rationale users can pass to reviewers (`SP10`).

---

### SP5 Nothing happens to the data unless the user does it

**Position.** CurveBook flags, explains, and records. It never silently excludes a value, transforms data, or switches method on its own; any data-dependent removal is an explicit, recorded user step.

- **SP5.1 Changes to the data are recorded acts.** Excluding values, transforming or normalising data, or substituting a test MUST be a visible user act recorded in the result and methods report so the path from raw data is retraced (virtue V1; Gelman & Hennig, 2017). For control normalisation (`SPA18`), the record states what was divided by what and whether control variation remains in the test. *Check: review.*
- **SP5.2 Missing data and their implications are reported.** Results MUST report exact *n* per group and how many observations were unused and why, separating missing values from user exclusions and, when present, below-detection-limit (censored) observations, and stating how missingness was handled (Percie du Sert et al., 2020; Helsel, 2006). For incomplete follow-up, identify complete-case or available-data analyses and their assumptions (e.g. missing at random conditional on observed data in a mixed model). If dropout may depend on unobserved outcomes, explain the risk of bias and assess sensitivity where feasible (Matthews et al., 1990). *Check: review.*
- **SP5.3 Exclusions record their reason.** CurveBook SHOULD let users record why a value was excluded, and the methods report SHOULD state the reasons per group—not only how many exclusions have one—and say so when there were none (Aguinis et al., 2013; Percie du Sert et al., 2020). *Check: review.*
- **SP5.4 Results are available with and without excluded values.** When values are excluded manually or via a user-triggered outlier rule (including ROUT), the all-data result SHOULD stay one choice away, and the methods report SHOULD state the observed change in the estimate and CI—leaving whether the shift matters scientifically to the user (`SP7.2`; Aguinis et al., 2013; virtue V7). Showing both cannot undo selection (`SP3.2`). Compare one change at a time and show both estimates and intervals. Flag changes in the estimand, such as moving from a mean difference to a rank-based measure of ordering (Steegen et al., 2016). *Check: planned (`SPD4`, `R26.12`).*
- **SP5.5 Flagged points are candidates, and each method says what it finds.** Outlier tools flag candidates (potential error, accurate unusual value, or influential point), never confirmed bad values; each method SHOULD state what kind of outlier it detects and what it assumes—for curve-fit rules such as ROUT, that model, weighting, and independence hold, and that clean Gaussian datasets still produce false flags in ~1–3 % of runs at *Q* = 1 % (Aguinis et al., 2013; Motulsky & Brown, 2006). *Check: review.*

*Trade-off:* No one-click silent "clean my data"; removing outliers takes an explicit recorded step.

---

### SP6 A fitted curve is a model, not a decoration

**Position.** Fitting a curve is a claim about how the system behaves: estimated parameters carry uncertainty where valid (`SP1.1`), residuals and fit diagnostics are part of the result (virtue V4), and comparing conditions compares models rather than eyeballing curves.

- **SP6.1 Parameterise lognormal positive parameters on the log scale.** For small dose–response and binding datasets (< 15–20 observations), CurveBook SHOULD prefer log-scale parameterisation for lognormal positive parameters (such as `logEC50`, `logIC50`, `logKd`, `logKi`, `log τ`, `log |nH|`), back-transforming a single fitted log parameter and its CI to a point estimate with asymmetric limits on the original scale—and reporting geometric means with back-transformed CIs when summarising estimates *across* replicate experiments—while keeping approximately Gaussian parameters (`Bmax`, `k_off`) linear (Ritz et al., 2015; Christopoulos, 1998). *Check: review.*
- **SP6.2 Distinguish fixed parameters, bounds, and relative vs. absolute effective doses.** Fixing a parameter *a priori* MUST be recorded separately from box-constrained estimation (Ritz et al., 2015). Derived effective doses (`EC50` / `IC50` / `EDx`) MUST state whether they are *relative* (between fitted asymptotes) or *absolute* (at a fixed response—appropriate only with a stable 100 % control; Sebaugh, 2011), and asymmetric 5PL models MUST NOT conflate `EC50` with the location parameter *c* (Gottschalk & Dunn, 2005). Relative potency between curves MUST note when non-parallelism makes potency vary with response level (Ritz et al., 2015). *Check: review.*
- **SP6.3 Unidentifiable parameters are flagged, and invalid intervals are omitted.** Report convergence, parameter identification, model fit and extrapolation separately. When a fit's information matrix is singular or ill-conditioned (e.g. flat 5PL *bg* trenches or severely correlated parameters, |*r*| > 0.99, a CurveBook threshold), CurveBook MUST keep the best-fit estimate flagged as ambiguous/unstable and omit invalid CIs rather than returning silent wrong fits or inflated SEs (Gottschalk & Dunn, 2005; Ritz et al., 2015), and SHOULD flag 4PL fits whose plateaus lack sufficient concentrations beyond the bend points (`SPA24`; Sebaugh, 2011). *Check: review.*
- **SP6.4 Compare curves by comparing models, and normalise only for display.** Comparing candidate models uses a fit criterion (AICc, or Extra-SS *F* / likelihood-ratio test when nested). Testing a specified parameter constraint (such as Hill slope = 1 or competitive Schild slope = 1) uses a nested model test, never a one-sample *t* test on asymptotic SEs. Estimating how much two curves differ uses a direct parameter contrast or relative potency with its CI, never eyeballing curves or two-way ANOVA that ignores *X* order (Ritz et al., 2015; Lew & Angus, 1995). Normalising a dose–response curve relative to control (dose 0) SHOULD be computed from the fitted model for display rather than modifying raw data before fitting (`SPA18`, `SP5.1`; Ritz et al., 2015). *Check: review.*
- **SP6.5 Fit raw data, not linearising transforms or smoothed curves.** CurveBook SHOULD NOT fit nonlinear parameters from linearising transforms (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard, linear Schild plots) or pre-smoothed data (`SPA22`); linearising plots are display-only (Dowd & Riggs, 1965; Leatherbarrow, 1990; Lew & Angus, 1995). Normalised values outside 0–100 % SHOULD NOT be deleted, and empirical `1/SD²` weighting SHOULD NOT be used with few replicates. *Check: review.*
- **SP6.6 Honest diagnostics and model comparison.** Nonlinear fit quality SHOULD NOT be judged or compared by *R*² alone (`SPA23`); pair with residual SD (*s*<sub>*y·x*</sub>), residual plots, runs test, and parameter correlations (Spiess & Neumeyer, 2010). Model comparisons (Extra-SS *F* or AICc) SHOULD use identical data, *Y* scale, and weights; pure robust fits MUST NOT be used to compare models, because each model weights points differently (Motulsky & Brown, 2006). Choose one comparison method beforehand (`SP3.2`), and never use "statistically significant" or "reject" in AICc wording—report ΔAICc, Akaike weights, and evidence ratios (Burnham & Anderson, 2004). *Check: review.*
- **SP6.7 Dose 0 stays at zero.** When dose 0 is present, estimation MUST keep it at exact 0—never silently adding an arbitrary constant (`SPA21`)—and log-axis plots SHOULD show it via a broken axis (Ritz et al., 2015). *Check: review.*
- **SP6.8 Intervals fit the data's scarcity.** CurveBook SHOULD prefer profile-likelihood / *F*-test contour or design-matched bootstrap CIs over asymptotic Wald CIs when data are scarce or intervals are asymmetric or unbounded (Meeker & Escobar, 1995; Venzon & Moolgavkar, 1988), and SHOULD distinguish 95 % confidence bands (mean curve) from 95 % prediction bands (future observations). Robust nonlinear fits SHOULD still report parameter uncertainty rather than omitting SEs (Ritz et al., 2015). *Check: review (`SPD10`).*

*Trade-off:* Fit sheets are longer than a bare parameter list, and ambiguity flags refuse to print fake intervals when a plateau is missing.

---

### SP7 One study is one study

**Position.** Results are evidence from a particular study. A shared protocol can support combining runs. The scientist decides which runs to combine and identifies any separate replications. If a separate replication is included in a pooled analysis, its result remains identifiable. CurveBook explains what each number means, which conclusions the study supports, and when small samples make estimates fragile. Generated text MUST make causal claims only when the design and stated assumptions support them. Generalising to other settings requires evidence from those settings.

- **SP7.1 *P* values, *q* values, S-values, and intervals are described accurately.** Explanations MUST define a *P* value as the probability of a result at least as extreme if the null and model assumptions hold—never as the probability the null is true, the probability chance produced the result, or 1 − *P* as replication probability; *q* values MUST NOT be described as the false-positive probability of one test, and S-values MUST be described as refutational information against the hypothesis and assumptions, never as support (Krzywinski & Altman, 2013c, 2014b; Rafi & Greenland, 2020). Confidence intervals MUST be described via compatibility / long-run coverage, never as a 95 % chance of containing the true value or capturing a replication mean, and explanations SHOULD discuss both ends (Greenland et al., 2016; Wasserstein et al., 2019; Rafi & Greenland, 2020). *Check: review.*
- **SP7.2 Statistical significance is not importance or proof.** CurveBook MUST NOT present a significant result as proof or practical importance, or a non-significant result as unimportant or evidence of no effect (Gelman & Stern, 2006; Gigerenzer, 2018). When the scientist supplies a threshold for a meaningful effect, interpret both ends of the interval against it, even outside equivalence testing (Lakens et al., 2018). *Check: review.*
- **SP7.3 Assumption checks are described accurately.** A non-rejecting assumption test MUST NOT be presented (in wording or status) as confirming the assumption; explanations SHOULD note low power at small *n* and sensitivity to trivial departures at large *n* (Rochon et al., 2012; Christopoulos, 1998). *Check: review (`SPD3`).*
- **SP7.4 Letter displays say what the letters mean.** Any compact letter display MUST state, next to the letters or in the methods report, that means sharing at least one letter are not significantly different, naming the test and α. Wording MUST NOT imply that differing letter sets (`ab` vs `bc`) mean a difference or that a shared letter proves equality (Piepho, 2018). *Check: review (`SPD6`).*
- **SP7.5 Small samples and unreachable significance are noted.** When any group has *n* ≤ 5 independent observations, the result's **details drawer** (never a banner on every result, per `SP10`) SHOULD include one combined note stating that variance and uncertainty are imprecisely estimated, strong skew or extreme values can make approximate *P* values (including Welch's) unreliable, and significant small-sample estimates tend to overstate effects (Gelman & Carlin, 2014; Mendeş & Akkartal, 2010; Krzywinski & Altman, 2013b). When a test's smallest attainable *P* value at its sample size (after multiplicity correction) exceeds α, the result SHOULD say significance could not be reached (Krzywinski & Altman, 2014c). *Check: planned.*

*Trade-off:* Generated prose is more hedged than some users would like.

---

### SP8 Every result is a record

**Position.** A CurveBook result records what ran and how it was produced. It names the method and settings used, records any exclusions, transformations, or approximations, and states the assumptions that matter for interpreting the result. Saved results stay intact across versions, and unchanged analyses rerun deterministically on the same platform within a release.

- **SP8.1 Results say what ran, with bounded reproducibility.** Results and methods reports MUST state the method that actually executed—including fallbacks, approximations, exclusions, corrections, and settings—and MUST say what counted towards *n* (e.g. six matched pairs) and where independence was assumed. Report the scientist's labels for the unit and estimand. Mark omitted labels as unspecified (virtues V1, V4; `pitfalls.md` #10). Reproducibility covers two distinct promises:
  - **Reopening** a saved project MUST preserve the exact stored results and executed method across versions (`SP4.3`).
  - **Rerunning** an unchanged analysis on the same data MUST produce identical outputs on the same platform within a release and agree within documented numerical tolerances across supported platforms. CurveBook MUST record explicit seeds for resampling methods (bootstrap, permutation) and note version or algorithm changes across releases (`AGENTS.md` `D1`).
  *Check: review (`SPD11`).*
- **SP8.2 The reference distribution is stated.** When an approximation replaces an exact reference distribution (e.g. normal in place of *t*), the result and methods report MUST say so (Krzywinski & Altman, 2013c). *Check: review.*
- **SP8.3 Assumptions—checked and uncheckable—are recorded.** Each test result SHOULD record in its details drawer and methods report (never as a repetitive result-sheet banner, per `SP10`) the null hypothesis and supporting assumptions for the reported interpretation (documented per test in [`reference/analyses.md`](reference/analyses.md); Fay & Proschan, 2010). For paired nonparametric analyses, report the sample median of paired differences as a descriptive summary (not the difference of group medians; Weissgerber et al., 2015) and label Wilcoxon signed-rank's Hodges–Lehmann interval with its symmetry assumption. Also list assumptions the data cannot check: experimental-unit independence ([§1.1](#11-what-statistics-means-here); Lazic et al., 2018), representative sampling, replicate level, and for survival analyses the extent of follow-up (median follow-up and number at risk) alongside non-informative censoring (Pocock et al., 2002). *Check: planned (`SPD2`).*
- **SP8.4 Follow-up families default to family-wise control.** Define the family by the scientific question. Family-wise error control limits the chance of any false rejection in that family (Bender & Lange, 2001). A pre-specified contrast does not require a significant omnibus test unless the planned procedure does. For independent group means, use Games–Howell for all pairs and Holm-adjusted Welch tests for comparisons with a control. If equal variances are explicitly assumed, use Tukey–Kramer for all pairs and Dunnett against a control. For other pre-specified contrasts, apply Holm to tests from the chosen model. Factorial ANOVA, nested ANOVA, and ANCOVA do not run follow-ups automatically because the comparison family depends on the scientific question; when the user enables post-hoc comparisons, family-wise methods (Tukey HSD, Dunnett, Holm–Šídák, Holm–Bonferroni) are offered first (`crates/ui-egui/src/egui_shell/stats_modals/stat_params_tabs.rs`). Error control can be approximate in small samples (Games & Howell, 1976). Unadjusted and FDR results stay one choice away (Rothman, 1990). Screening and user-supplied *P*-value stacks retain their FDR default. *Check: review (`SPD15`).*
- **SP8.5 Optional pre-specified / exploratory tag.** Users MAY tag an analysis as Pre-specified or Exploratory (unset by default). The result and methods report MUST identify a supplied tag as the scientist's declaration. It cannot verify when choices were made or override a post-selection label (`SP3.2`). Exploratory analyses still show numeric *P* values labelled as exploratory (Gelman & Loken, 2013; Bender & Lange, 2001; Steegen et al., 2016). *Check: planned.*
- **SP8.6 Adjusted results say so, and nothing is hidden.** Multi-comparison results MUST state the family and its size, the correction (or none) and the error rate controlled, and whether each *P* value is adjusted. Results MUST label intervals as marginal (one contrast) or simultaneous (the family). Use simultaneous intervals for family-wide coverage claims. Adjusting *P* values alone does not adjust the intervals. FDR values MUST be labelled *q* values (or FDR-adjusted), and unadjusted results SHOULD state the expected number of false positives under the universal null. Results MUST report every comparison in the family and MUST NOT offer a view that hides non-significant ones (Gelman & Loken, 2013; Krzywinski & Altman, 2014b). A figure MAY annotate a subset the author chooses. It MUST then state how many of the family's comparisons are shown, for example "3 of 10 comparisons shown", and its caption MUST say how they were selected. CurveBook MUST NOT select a subset by default. *Check: review (`SPD17`, `SPD19`).*
- **SP8.7 Random allocation and row sampling draw an unpredictable seed by default and record it.** Subject-to-group allocation (`table.randomizeGroups`) and random row sampling (`table.randomSampleRows`, `transform.random_sample`) MUST draw a fresh, unpredictable JS-safe seed (`1..=2^53−1`) whenever no seed is supplied, record that seed in the schedule or result metadata (`randomization.seed`, `sample.seed`, or the analysis spec seed) and in crash-recovery journals, and reproduce the identical allocation or sample whenever an explicit seed is supplied (Percie du Sert et al., 2020; virtues V1, V3). Saved schedules and random-sample analyses reopen with their recorded seeds (`SP4.3`). Resampling and synthetic-data procedures (bootstrap, permutation tests, distribution simulation, and Monte Carlo) retain fixed default seeds so repeated runs of an unchanged analysis remain identical (`SP8.1`). *Check: automated tests.*

---

### SP9 (retired)

Retired 2026-12-11. Its mixed-model requirement moved to `SP3.7`; the ID is not reused.

---

### SP10 Explain once, then get out of the way

**Position.** CurveBook's users are capable scientists who know their experiments better than software does. CurveBook surfaces what they may want to act on—once and briefly—and puts routine caveats in the details drawer rather than interrupting the result sheet.

- **SP10.1 Few notes, each worth reading.** A result-sheet note appears only when it could change what the user does. Universal caveats (small *n* under `SP7.5`, uncheckable assumptions under `SP8.3`) belong in the details drawer, documentation, or methods report—never as a banner on every result. *Check: planned audit of existing notes against [`interface-design.md` §11](interface-design.md#11-usability-guidelines).*
- **SP10.2 Every note offers something.** One plain sentence naming what was noticed and what the user can do (e.g. *"The control's own variation isn't in this test. Comparing with the control directly would include it."*), with details one choice away. A note prompted by an assumption check states the consequence without naming a replacement (`SP3.3`). *Check: review.*
- **SP10.3 Non-blocking and non-lecturing.** When an interval or test is undefined, CurveBook MUST omit it and explain why. An assumption warning alone does not invalidate a calculation. Advisory notes never block or require confirmation, stay dismissed once dismissed, and treat user choices (Student's *t*, SD bars, stars) as deliberate—no "you should", no "be careful", no exclamation marks. *Check: review.*
- **SP10.4 Reasons on demand and quick setup.** "Why this default?" gives a brief rationale, states when the default applies, and offers a reviewer-ready sentence. When the selected analysis and explicit table assignments already provide the inputs the method requires, CurveBook proceeds through the standard setup; it remembers design answers the scientist supplies and keeps them editable, and suggestions based on table layout remain suggestions until accepted. CurveBook asks for a missing input in the existing setup only when the selected method requires it to run, such as equivalence bounds, subject matching for a repeated-measures analysis, or the control group for Dunnett's test. Unit and estimand labels are optional. The report still explains what counts towards *n* (`SP8.1`). *Check: review.*

*Trade-off:* Some caveats a statistician would mention stay in the details drawer—the right trade, because a banner shown on every result is read on none.

---

### SP11 Plan with a design analysis, not only power

**Position.** Power describes how often a design would detect an assumed effect. Among results that reach significance, Type S error measures how often the estimated sign is wrong. The exaggeration ratio compares the average absolute estimate among those results with the assumed effect magnitude.

- **SP11.1 Power describes a design, not a result.** CurveBook MUST NOT compute power, Type S error, or exaggeration from a result's own observed effect, nor present post-hoc power or detectable effect as evidence for the null (Greenland et al., 2016; Hoenig & Heisey, 2001). Power-tool explanations SHOULD state they are for planning and point finished studies to CIs or equivalence tests. Planning SHOULD also report Type S error rate and exaggeration ratio for a user-supplied external effect size (`R26.15`; Gelman & Carlin, 2014). Power, Type S error and exaggeration reported together MUST use the same stated sampling model and decision rule. The same design analysis MAY be run after data collection with an external effect size. CurveBook reports the exaggeration ratio as a property of the specified design and keeps the observed estimate as reported. *Check: review (`SPD8`, `R26.15`).*

*Trade-off:* Design analysis requires an external effect size supplied by the user, so it lives in planning rather than on every result.

---

## 4. Where the rules live today

These documents provide related contributor rules, implementation details, and user guidance.

| Where | What it says | Virtues |
|---|---|---|
| [`AGENTS.md`](../AGENTS.md#1-hard-rules-must) `D1` | Every routine cites a source, tests edge cases, and validates against an independent oracle. | V2, V3, V4 |
| [`statistics-implementation.md`](implementation/statistics-implementation.md#6-plain-language-analysis-checklists--verification-standard) | Method inventory and diagnostics-only checklist (`R9.7`): reports checks, never prescribes switches or exclusions. | V1, V4, V6 |
| [`pitfalls.md` #10](pitfalls.md#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) | Methods reports describe what actually ran; one-sided directions are chosen in advance. | V1, V3 |
| [`interface-design.md` I6.10](interface-design.md#6-micro-copy-and-labels) & [`file-formats.md`](file-formats.md) | Numeric *P* values by default; significance stars are opt-in (`show_significance_stars`). | Gelman & Stern |
| [`interpreting-results.md`](reference/interpreting-results.md) | User guide on *P* values, CIs, S-values, and equivalence testing (TOST). | V1, Gelman & Stern |
| [`verification.html`](verification.html) | Public page on NIST benchmarks and R oracles. | V1, V3 |

---

## 5. Deviations

Known gaps between the requirements and current code (not yet exhaustively audited):

| ID | Requirement | Gap |
|---|---|---|
| `SPD2` | `SP8.3` | No analysis checklist or details drawer lists uncheckable assumptions (independence, sampling), apart from a note on AUC standard errors. |
| `SPD4` | `SP5.4` | **Parked.** Nonlinear regression's ROUT `Eliminate` option refits without flagged points and states so, but does not show the all-points fit alongside (`crates/fit/src/result/`); explicitly parked and not redirected to manual-exclusion sensitivity (`R26.12`). |
| `SPD6` | `SP7.4` | No generated caption, legend, or methods-report sentence explains compact letter displays; the glossary defines them without naming test or α (`crates/chart/src/column_grouped/brackets_cld.rs`, `docs/reference/glossary.md`). |
| `SPD7` | `SP1.1` | Audit which effect sizes results present for inference and supply validated intervals where supported. Paired Cohen's *d*<sub>z</sub> (Hedges' *g*<sub>z</sub> has an interval), one-way ANOVA ω², Cliff's delta, and rank-biserial *r* currently appear without intervals. |
| `SPD8` | `SP11.1` | Power tools label the power at the rounded-up integer sample size "Achieved power", a phrase commonly used for post-hoc power. |
| `SPD10` | `SP6.8` | **Parked.** Pure Robust nonlinear fitting (`FitMethod::RobustCauchy`) suppresses parameter SEs and CIs (`InferenceAvailability::NotApplicableInRobustMode`) rather than reporting information-type or bootstrap uncertainty; explicitly parked pending Open Call 1 (small-sample 4PL coverage/runtime benchmark vs. amending `SP6.8`). |
| `SPD16` | `SP1.3` | Log-scale methods (ratio paired *t*, lognormal *t*, lognormal ANOVA) report fold changes with back-transformed asymmetric intervals, but only as separate method choices; nothing leads with them for positive multiplicative data. |
| `SPD17` | `SP8.6` | Multiple-comparison results label simultaneous intervals but do not label unadjusted intervals as marginal, and unadjusted families do not state the expected number of false positives under the universal null. |
| `SPD18` | `SP2.3` | Nested graphs summarise unit means and omit inferential bars for a single unit (`R24.8`), but no legend or methods-report line states the unit count and what the points and bars show. |
| `SPD19` | `SP8.6` | The pairwise dialog ("Show significant pairs only") and `graph.addComparisonBrackets` (`significant_only`) can leave non-significant comparisons off a figure. Both are off by default. No generated line was found that states how many comparisons are shown or how they were selected. |

**Resolved deviations.**
- `SPD1` (`SP1.6`): Resolved. `ResultTabSeContext` (`crates/doc/src/result/rounding.rs`), `format_estimate_with_se`, and `format_ci_bounds_with_se` (`crates/math/src/format.rs`) apply Cole (2015) uncertainty-driven display rounding (2 significant digits on SE, CI bounds matching the estimate's decimal places, fallback 3 significant digits when SE is unavailable) across the desktop results view (`crates/ui-egui/src/egui_shell/results_view/`), generated methods reports (`crates/methods-report/src/results.rs`), and Office exports (`crates/engine/src/services/export/ooxml.rs`), while preserving full `f64` precision in stored `ResultCell` values, raw copies, and data exports.
- `SPD3` (`SP7.3`): Resolved. All newly calculated statistical and nonlinear curve-fitting assumption checklists emit `ChecklistStatus::Info` rather than `ChecklistStatus::Pass` (zero `Pass` items across `crates/stats` and `crates/fit`), retaining `ChecklistStatus::Pass` only when deserializing reopened legacy projects (Decision 17).
- `SPD5` (`SP3.4`): Resolved for newly calculated results. Student's *t* reports variance-test findings and their implications without a `Violated` gate. Reopened results retain their saved checklists.
- `SPD9` (`SP3.5`): Resolved. Enabling TOST equivalence testing leaves bounds unset (`EquivalenceSpec::unset()`) until the user enters finite `lower < upper`, and `EquivalenceSpec::reason` is reported in both the TOST result tab (`Bounds rationale`) and the generated methods report alongside the bounds and unit.
- `SPD11` (`SP8.1`): Resolved. `AnalysisSpec` (`crates/doc/src/analysis.rs`) stores optional `experimental_unit` and `target_estimand` fields (alongside optional sheet-level `study_design: Option<StudyDeclaration>` in `crates/doc/src/links.rs`), exposed in the analysis parameters modal (`crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs`) and engine commands (`crates/engine/src/cmd/analysis/mod.rs`), and emitted in generated methods reports (`crates/methods-report/src/lib.rs`) marked `"Unspecified"` when omitted.
- `SPD12` (`SP3.2`): Resolved. `RocSpec` (`crates/doc/src/analysis/biostats_anova.rs`) supports an optional `prespecified_cutpoint` evaluated in a dedicated `"Pre-specified cutpoint performance"` tab (`evaluate_roc_prespecified_cutpoint` in `crates/stats-categorical/src/roc.rs`), while the data-driven maximum Youden's *J* columns are explicitly labelled `(exploratory)` with an Ewald (2006) optimism-bias footnote and checklist item.
- `SPD13` (`SP2.2`): Resolved. New Column, Grouped, and Nested graphs default to individual points with a mean crossbar and `ErrorBarMetric::ConfidenceInterval95` (95 % CI), omitting the default 95 % CI bar at *n* ≤ 3 without overriding user-chosen error bars, while contingency tables keep count bars, paired columns keep before–after lines, and saved `LegacyV1` figures render unchanged.
- `SPD14` (`SP4.2`): Resolved. New unpaired two-group and one-way ANOVA analyses default to `TwoGroupMethod::WelchT` and single-omnibus `OneWayMethod::WelchAnova`, keeping Student's *t*, ordinary ANOVA, and `BrownForsytheAndWelch` available as explicit choices and preserving saved projects on reopen.
- `SPD15` (`SP8.4`): Resolved. One-way ANOVA defaults to family-wise follow-ups matched to the omnibus method (`GamesHowell` / Holm-adjusted Welch for Welch's ANOVA; `TukeyHsd` / `Dunnett` for ordinary ANOVA); multi-column one-sample tests and 3+ cohort Kaplan–Meier survival comparisons default to `HolmBonferroni` in new desktop and engine runs (1–2 cohorts remain unadjusted); row-wise tests and *P*-value stacks retain Benjamini–Hochberg FDR; factorial, nested, and ANCOVA leave follow-ups off until the user selects a family (offering FWER methods first, with two-way ANOVA defaulting to Holm–Šídák when opted in); and `MultiplicitySpec::default()` retains `MultiplicityMethod::None` solely so legacy saved files omitting the field deserialize unchanged (`SP4.3`).

---

## 6. References

- **Aguinis, H., Gottfredson, R. K. & Joo, H. (2013).** Best-practice recommendations for defining, identifying, and handling outliers. *Organizational Research Methods* **16**(2), 270–301. <https://doi.org/10.1177/1094428112470848>
- **Altman, D. G. & Royston, P. (2006).** The cost of dichotomising continuous variables. *BMJ* **332**(7549), 1080. <https://doi.org/10.1136/bmj.332.7549.1080>
- **Baguley, T. (2009).** Standardized or simple effect size: What should be reported? *British Journal of Psychology* **100**, 603–617. <https://doi.org/10.1348/000712608X377117>
- **Bender, R. & Lange, S. (2001).** Adjusting for multiple testing—when and how? *Journal of Clinical Epidemiology* **54**(4), 343–349. <https://doi.org/10.1016/S0895-4356(00)00314-0>
- **Benjamini, Y., De Veaux, R. D., Efron, B., Evans, S., Glickman, M., Graubard, B. I., He, X., Meng, X.-L., Reid, N., Stigler, S. M., Vardeman, S. B., Wikle, C. K., Wright, T., Young, L. J. & Kafadar, K. (2021).** The ASA president's task force statement on statistical significance and replicability. *Annals of Applied Statistics* **15**(3), 1084–1085. <https://doi.org/10.1214/21-AOAS1501>
- **Burnham, K. P. & Anderson, D. R. (2004).** Multimodel inference: Understanding AIC and BIC in model selection. *Sociological Methods & Research* **33**(2), 261–304. <https://doi.org/10.1177/0049124104268644>
- **Christopoulos, A. (1998).** Assessing the distribution of parameters in models of ligand–receptor interaction: to log or not to log. *Trends in Pharmacological Sciences* **19**(9), 351–357. <https://doi.org/10.1016/S0165-6147(98)01240-1>
- **Cole, T. J. (2015).** Too many digits: the presentation of numerical data. *Archives of Disease in Childhood* **100**(7), 608–609. <https://doi.org/10.1136/archdischild-2014-307149>
- **Cumming, G., Fidler, F. & Vaux, D. L. (2007).** Error bars in experimental biology. *Journal of Cell Biology* **177**(1), 7–11. <https://doi.org/10.1083/jcb.200611141>
- **Curran-Everett, D. (2013).** Explorations in statistics: the analysis of ratios and normalized data. *Advances in Physiology Education* **37**(3), 213–219. <https://doi.org/10.1152/advan.00053.2013>
- **Delacre, M., Lakens, D. & Leys, C. (2017).** Why psychologists should by default use Welch's *t*-test instead of Student's *t*-test. *International Review of Social Psychology* **30**(1), 92–101. <https://doi.org/10.5334/irsp.82>
- **Delacre, M., Leys, C., Mora, Y. L. & Lakens, D. (2019).** Taking parametric assumptions seriously: arguments for the use of Welch's *F*-test instead of the classical *F*-test in one-way ANOVA. *International Review of Social Psychology* **32**(1), 13. <https://doi.org/10.5334/irsp.198>
- **Dowd, J. E. & Riggs, D. S. (1965).** A comparison of estimates of Michaelis–Menten kinetic constants from various linear transformations. *Journal of Biological Chemistry* **240**(2), 863–869. <https://doi.org/10.1016/S0021-9258(17)45254-9>
- **Ewald, B. (2006).** Post hoc choice of cut points introduced bias to diagnostic research. *Journal of Clinical Epidemiology* **59**(8), 798–801. <https://doi.org/10.1016/j.jclinepi.2005.11.025>
- **Fay, M. P. & Proschan, M. A. (2010).** Wilcoxon–Mann–Whitney or *t*-test? On assumptions for hypothesis tests and multiple interpretations of decision rules. *Statistics Surveys* **4**, 1–39. <https://doi.org/10.1214/09-SS051>
- **Games, P. A. & Howell, J. F. (1976).** Pairwise multiple comparison procedures with unequal *N*'s and/or variances: A Monte Carlo study. *Journal of Educational Statistics* **1**(2), 113–125. <https://doi.org/10.3102/10769986001002113>
- **Gelman, A. & Carlin, J. (2014).** Beyond power calculations: assessing Type S (sign) and Type M (magnitude) errors. *Perspectives on Psychological Science* **9**(6), 641–651. <https://doi.org/10.1177/1745691614551642>
- **Gelman, A. & Hennig, C. (2017).** Beyond subjective and objective in statistics (with discussion). *Journal of the Royal Statistical Society: Series A (Statistics in Society)* **180**(4), 967–1033. <https://doi.org/10.1111/rssa.12276>
- **Gelman, A. & Loken, E. (2013).** The garden of forking paths: Why multiple comparisons can be a problem, even when there is no "fishing expedition" or "p-hacking" and the research hypothesis was posited ahead of time. Unpublished manuscript, Department of Statistics, Columbia University, 14 November 2013. Shorter published version: Gelman, A. & Loken, E. (2014). *American Scientist* **102**(6), 460. <https://doi.org/10.1511/2014.111.460>
- **Gelman, A. & Stern, H. (2006).** The difference between "significant" and "not significant" is not itself statistically significant. *The American Statistician* **60**(4), 328–331. <https://doi.org/10.1198/000313006X152649>
- **Gigerenzer, G. (2018).** Statistical rituals: The replication delusion and how we got there. *Advances in Methods and Practices in Psychological Science* **1**(2), 198–218. <https://doi.org/10.1177/2515245918771329>
- **Gottschalk, P. G. & Dunn, J. R. (2005).** The five-parameter logistic: A characterization and comparison with the four-parameter logistic. *Analytical Biochemistry* **343**(1), 54–65. <https://doi.org/10.1016/j.ab.2005.04.035>
- **Greenhouse, S. W. & Geisser, S. (1959).** On methods in the analysis of profile data. *Psychometrika* **24**(2), 95–112. <https://doi.org/10.1007/BF02289823>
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
- **Leatherbarrow, R. J. (1990).** Using linear and non-linear regression to fit biochemical data. *Trends in Biochemical Sciences* **15**(12), 455–458. <https://doi.org/10.1016/0968-0004(90)90295-M>
- **Lew, M. (2007).** Good statistical practice in pharmacology: Problem 2. *British Journal of Pharmacology* **152**(3), 299–303. <https://doi.org/10.1038/sj.bjp.0707372>
- **Lew, M. J. & Angus, J. A. (1995).** Analysis of competitive agonist–antagonist interactions by nonlinear regression. *Trends in Pharmacological Sciences* **16**(10), 328–337. <https://doi.org/10.1016/S0165-6147(00)89066-5>
- **Lord, S. J., Velle, K. B., Mullins, R. D. & Fritz-Laylin, L. K. (2020).** SuperPlots: Communicating reproducibility and variability in cell biology. *Journal of Cell Biology* **219**(6), e202001064. <https://doi.org/10.1083/jcb.202001064>
- **Matthews, J. N. S., Altman, D. G., Campbell, M. J. & Royston, P. (1990).** Analysis of serial measurements in medical research. *BMJ* **300**(6719), 230–235. <https://doi.org/10.1136/bmj.300.6719.230>
- **Maxwell, S. E., Delaney, H. D. & Kelley, K. (2017).** *Designing Experiments and Analyzing Data: A Model Comparison Perspective* (3rd ed.). Routledge. <https://doi.org/10.4324/9781315642956>
- **McNeish, D. & Stapleton, L. M. (2016).** Modeling clustered data with very few clusters. *Multivariate Behavioral Research* **51**(4), 495–518. <https://doi.org/10.1080/00273171.2016.1167008>
- **Meeker, W. Q. & Escobar, L. A. (1995).** Teaching about approximate confidence regions based on maximum likelihood estimation. *The American Statistician* **49**(1), 48–53. <https://doi.org/10.1080/00031305.1995.10476112>
- **Mendeş, M. & Akkartal, E. (2010).** Comparison of ANOVA *F* and WELCH tests with their respective permutation versions in terms of Type I error rates and test power. *Kafkas Üniversitesi Veteriner Fakültesi Dergisi* **16**(5), 711–716. <https://doi.org/10.9775/kvfd.2009.1507>
- **Motulsky, H. J. & Brown, R. E. (2006).** Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* **7**, 123. <https://doi.org/10.1186/1471-2105-7-123>
- **Percie du Sert, N., Hurst, V., Ahluwalia, A., Alam, S., Avey, M. T., Baker, M., et al. (2020).** The ARRIVE guidelines 2.0: Updated guidelines for reporting animal research. *PLoS Biology* **18**(7), e3000410. <https://doi.org/10.1371/journal.pbio.3000410>
- **Piepho, H.-P. (2018).** Letters in mean comparisons: what they do and don't mean. *Agronomy Journal* **110**(2), 431–434. <https://doi.org/10.2134/agronj2017.10.0580>
- **Pocock, S. J., Clayton, T. C. & Altman, D. G. (2002).** Survival plots of time-to-event outcomes in clinical trials: good practice and pitfalls. *The Lancet* **359**(9318), 1686–1689. <https://doi.org/10.1016/S0140-6736(02)08594-X>
- **Rafi, Z. & Greenland, S. (2020).** Semantic and cognitive tools to aid statistical science: replace confidence and significance by compatibility and surprise. *BMC Medical Research Methodology* **20**, 244. <https://doi.org/10.1186/s12874-020-01105-9>
- **Ritz, C., Baty, F., Streibig, J. C. & Gerhard, D. (2015).** Dose-response analysis using R. *PLoS ONE* **10**(12), e0146021. <https://doi.org/10.1371/journal.pone.0146021>
- **Rochon, J., Gondan, M. & Kieser, M. (2012).** To test or not to test: Preliminary assessment of normality when comparing two independent samples. *BMC Medical Research Methodology* **12**, 81. <https://doi.org/10.1186/1471-2288-12-81>
- **Rothman, K. J. (1990).** No adjustments are needed for multiple comparisons. *Epidemiology* **1**(1), 43–46. <https://pubmed.ncbi.nlm.nih.gov/2081237/>
- **Royston, P. & Parmar, M. K. B. (2013).** Restricted mean survival time: an alternative to the hazard ratio for the design and analysis of randomized trials with a time-to-event outcome. *BMC Medical Research Methodology* **13**, 152. <https://doi.org/10.1186/1471-2288-13-152>
- **Sebaugh, J. L. (2011).** Guidelines for accurate EC50/IC50 estimation. *Pharmaceutical Statistics* **10**(2), 128–134. <https://doi.org/10.1002/pst.426>
- **Spiess, A.-N. & Neumeyer, N. (2010).** An evaluation of *R*² as an inadequate measure for nonlinear models in pharmacological and biochemical research: a Monte Carlo approach. *BMC Pharmacology* **10**, 6. <https://doi.org/10.1186/1471-2210-10-6>
- **Steegen, S., Tuerlinckx, F., Gelman, A. & Vanpaemel, W. (2016).** Increasing transparency through a multiverse analysis. *Perspectives on Psychological Science* **11**(5), 702–712. <https://doi.org/10.1177/1745691616658637>
- **Vaux, D. L. (2012).** Know when your numbers are significant. *Nature* **492**, 180–181. <https://doi.org/10.1038/492180a>
- **Venzon, D. J. & Moolgavkar, S. H. (1988).** A method for computing profile-likelihood-based confidence intervals. *Journal of the Royal Statistical Society: Series C (Applied Statistics)* **37**(1), 87–94. <https://doi.org/10.2307/2347496>
- **Wasserstein, R. L., Schirm, A. L. & Lazar, N. A. (2019).** Moving to a world beyond "*p* < 0.05". *The American Statistician* **73**(sup1), 1–19. <https://doi.org/10.1080/00031305.2019.1583913>
- **Weissgerber, T. L., Milic, N. M., Winham, S. J. & Garovic, V. D. (2015).** Beyond bar and line graphs: time for a new data presentation paradigm. *PLoS Biology* **13**(4), e1002128. <https://doi.org/10.1371/journal.pbio.1002128>
- **Zimmerman, D. W. (2004).** A note on preliminary tests of equality of variances. *British Journal of Mathematical and Statistical Psychology* **57**(1), 173–181. <https://doi.org/10.1348/000711004849222>

---

## Appendix A. Practices CurveBook should make harder

Lookup table grouped by workflow stage (stable `SPA` IDs preserved). Entries describe practices, not motives; practices that occur before data enter CurveBook can only be noted, not prevented.

### Design and planning

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA4` | Using a standard method without considering whether it suits the design | Gelman & Hennig (2017) | Design questions lead (`SP3`); uncheckable assumptions recorded (`SP8.3`) |
| `SPA7` | Showing error bars or *P* values for a single "representative" experiment (*n* = 1) | Cumming et al. (2007); Vaux (2012); Lord et al. (2020) | Single-unit nested graphs warn and omit inferential bars (`R24.8`) |
| `SPA8` | Repeating an experiment until *P* < 0.05 | Vaux (2012) | Outside CurveBook's view; optional Pre-specified / Exploratory tag (`SP8.5`) |
| `SPA16` | Taking a significant estimate from a small study at face value, or using it to plan the next study | Gelman & Carlin (2014) | Small-sample exaggeration note (`SP7.5`); design analysis in planning (`SP11.1`) |
| `SPA20` | Choosing equivalence bounds after seeing the data, or from a stock effect size such as *d* = 0.5 | Lakens et al. (2018) | User-supplied bounds with optional reason; no stock presets (`SP3.2`, `SP3.5`) |

### Enter and clean

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA13` | Removing outlying points before establishing they are errors, then testing what is left | Aguinis et al. (2013); Gelman & Loken (2013) | Outlier tools flag candidates; removal is a recorded step with all-data view (`SP5`) |
| `SPA18` | Normalising data to control (= 100 % with zero variance) and running one-way ANOVA or a one-sample test against 100 % | Lew (2007) | Normalisation recorded (`SP5.1`); raw-data randomized block guidance (`SP3.1`, `SP10`) |
| `SPA19` | Dividing response *Y* by covariate *X* when *Y* vs. *X* is not a straight line through the origin | Curran-Everett (2013) | Plot *Y* vs. *X* (`SP2`); design guidance points to ANCOVA (`SP3.4`) |
| `SPA21` | Adding an arbitrary constant (e.g. `0.01`) to dose 0 so a log-dose model can run | Ritz et al. (2015) | Keep dose 0 at exact 0 during estimation; broken log axis on plots (`SP6.7`) |
| `SPA27` | Deleting nondetects (`<DL`) or substituting a fixed fraction of the detection limit (`DL/2`, `0`) | Helsel (2006) | Never substitute silently (`SP5`); count nondetects separately (`SP5.2`); left-censored methods on roadmap |

### Analyse

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA2` | Choosing a method because it needs no tuning, so it appears objective | Gelman & Hennig (2017) | Every default states its reason (`SP4.1`) |
| `SPA3` | Choosing a method because it "makes no assumptions", when rank tests also carry assumptions | Gelman & Hennig (2017); Delacre et al. (2017) | Each test states its null and supporting assumptions (`SP8.3`) |
| `SPA6` | Counting technical replicates (wells, aliquots, repeated readings) as independent samples | Cumming et al. (2007); Vaux (2012); Lazic et al. (2018) | Experimental units define *n* (`SP3.6`, `R24.8`); independence criteria recorded (`SP8.3`) |
| `SPA11` | Analysing paired, repeated, or blocked measurements as independent groups | Krzywinski & Altman (2014a, 2014d); Weissgerber et al. (2015) | Within-subject or blocked estimation on the chosen scale (`SP3.1`) |
| `SPA12` | Choosing the test from a preliminary normality or variance test of the same data | Rochon et al. (2012); Delacre et al. (2017); Gelman & Loken (2013) | Design-driven guidance only; diagnostics never prescribe switches (`SP3.2`–`SP3.4`, `SPD5`) |
| `SPA22` | Fitting nonlinear parameters from linearising transforms (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard, Schild) or pre-smoothed data | Dowd & Riggs (1965); Leatherbarrow (1990); Lew & Angus (1995) | Fit raw data directly; linearising plots are display-only (`SP6.5`) |
| `SPA23` | Judging nonlinear fit quality or selecting models by *R*² alone, or comparing fits on different data/weights | Spiess & Neumeyer (2010); Burnham & Anderson (2004) | Pair *R*² with *s*<sub>*y·x*</sub> and residuals; identical data/weights required (`SP6.6`) |
| `SPA24` | Reporting a relative 4PL EC50/IC50 from an incomplete curve lacking plateau data beyond both bend points | Sebaugh (2011) | Flag poorly supported plateaus and extrapolated midpoints (`SP6.3`) |
| `SPA26` | Dichotomising a continuous predictor (median split or minimum-*P* search), or treating a data-driven ROC cutpoint (max Youden's *J*) as confirmatory on the same sample | Altman & Royston (2006); Ewald (2006) | Model continuous predictors directly (`SP3.4`); no minimum-*P* search; label data-driven ROC cutpoints Exploratory (`SP3.2`, `SPD12`) |
| `SPA28` | Comparing serial measurements on the same subjects with separate tests at each time point (`*` / `ns` per time point) | Matthews et al. (1990); Bender & Lange (2001) | Show individual trajectories (`SP2.4`); prefer per-subject summary measures (`SP3.4`) |

### Read and report

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA1` | Presenting a data-dependent analysis without disclosing exploration and selection | Gelman & Hennig (2017); Gelman & Loken (2013) | Choices recorded (`SP5.1`); full families reported (`SP8.6`); Exploratory tag (`SP8.5`) |
| `SPA5` | Departing from a standard method without saying why | Gelman & Hennig (2017) | Executed method always stated (`SP8.1`); defaults state reasons (`SP4.1`) |
| `SPA10` | Inferring a difference from overlapping error bars, or from one significant and one non-significant result | Gelman & Stern (2006); Krzywinski & Altman (2013b); Cumming et al. (2007) | Report the comparison and its CI directly (`SP1.4`) |
| `SPA14` | Reporting only the comparisons that reached significance | Gelman & Loken (2013); Benjamini et al. (2021) | Report every comparison in the family (`SP8.6`) |
| `SPA15` | Reading a non-significant result as evidence of no effect, including via post-hoc power | Gigerenzer (2018); Hoenig & Heisey (2001); Greenland et al. (2016) | Accurate wording (`SP7.2`); no post-hoc power (`SP11.1`) |
| `SPA17` | Judging an effect by "small"/"medium"/"large" labels, or comparing standardised effects across designs | Baguley (2009) | Raw units lead; explicit subscripts; no benchmark labels (`SP1.3`) |
| `SPA25` | Reporting a hazard ratio alone when proportional hazards fail, or choosing an RMST horizon *t*\* post hoc | Royston & Parmar (2013) | Pair HRs with absolute survival summaries (`SP1.7`); pre-specify *t*\* (`SP3.2`) |

### Show

| ID | Practice | Sources | How CurveBook makes it harder |
|---|---|---|---|
| `SPA9` | Summarising small groups as bars of mean ± SEM, hiding the data and exaggerating separation | Cumming et al. (2007); Weissgerber et al. (2015) | Individual points + mean crossbar + 95 % CI by default (no bars); points + mean/median crossbar at *n* ≤ 3 (`SP2.2`) |
