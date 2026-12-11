# Feature Scope: Turning CurveBook's Statistical Philosophy into Software (draft)

> **Draft product scope.** High-level feature map translating [`statistical-philosophy.md`](statistical-philosophy.md) (`SPA1`–`SPA28`, `SPD1`–`SPD16`, and decisions 1–15 in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md)) into concrete software capabilities and delivery waves. Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).
>
> **Companion document:** Engineering PR breakdowns, crate touchpoints, schema migration steps, and verification commands live in [`statistical-philosophy-plan-draft.md`](statistical-philosophy-plan-draft.md) using the same wave IDs (`Phase 0`, `Wave 1`, `Wave 2a`, `Wave 2b`, `Wave 3`, `Wave 4`, `Wave 5`).

## Goal

Define *what* CurveBook will do for scientists across defaults, result sheets, graphics, analysis setup, curve fitting, and study planning so the shipped product matches the statistical philosophy end to end without inflating UI complexity (`SP10`, [`interface-design.md`](interface-design.md) `U1`–`U12`).

CurveBook already ships a substantial part of this foundation: exact *P* values, opt-in significance stars, profile-likelihood CIs with open/unbounded bounds, `Ambiguous` nonlinear-fit flagging, REML with Kenward–Roger degrees of freedom on nested models (`SP3.7`), per-cell exclusion notes, global curve fitting, opt-in Kaplan–Meier RMST, and prospective-only power tools. This scope covers **what changes or gets added**.

```mermaid
flowchart LR
    P0["Phase 0: Graduate Spec &\nPrune Backlog"]
    W1["Wave 1: Honesty, Wording &\nMissing CIs (no schema change)"]
    W2A["Wave 2a: Reproducibility Guard\n& Explicit Persistence"]
    W2B["Wave 2b: New Defaults,\nRounding & Ratio Display"]
    W3["Wave 3: Design Provenance,\nUnit Integrity & Blocked Runs"]
    W4["Wave 4: Curve Fitting &\nDose–Response (when unpinned)"]
    W5["Wave 5 (Fast-Follow):\nSensitivity & Design Analysis"]

    P0 --> W1
    W1 --> W2A
    W2A --> W2B
    W2B --> W3
    W3 --> W5
    W1 --> W4
```

---

## Core Guardrails

- **Three-tier quietness (`SP10`):** Every new disclosure has one strict surface home so CurveBook never becomes noisy or preachy:
  1. **Result Sheet / Bottom Banner:** Actionable, result-specific, one-sentence, dismissible notices only (never repetitive caveats, never exclamation marks, never lecturing).
  2. **Interpret & Details Studio (`Assumptions` tab):** Routine caveats (small-*n* limits, uncheckable assumptions, assumption check outputs, ROC optimism note).
  3. **Methods Report (`Methods` tab & exports):** Complete provenance (executed method, settings, seeds, experimental unit/estimand, exclusions + reasons, transforms, intent tag, CLD/multiplicity disclosures).
- **Saved projects never shift silently (`SP4.3`, `SP8.1`, decision 15):** Wave 2a lands before any default changes in Wave 2b. **Reopening** a saved project preserves its stored results, methods, and derived settings (including legacy RMST $\tau$) across versions. **Rerunning** an unchanged analysis reproduces identical output on the same platform within a release (and within documented tolerance across platforms), recording explicit seeds for resampling and noting algorithm changes across releases.

---

## Remaining Open Design Calls (Before Ticketing Specific Waves)

1. **Wave 4 — Pure robust parameter uncertainty (`SPD10`, `SP6.8`):** Choose between analytic **information-type / sandwich covariance** (Ritz et al., 2015, p. 7) and **design-matched residual bootstrap** (`r ≥ 10,000` resamples per Hesterberg, 2015, §§3.6, 5.1 — weighing multi-curve compute cost against asymmetry capture) before ticketing Wave 4.
2. **Wave 4 — Provisional `SP6.5`/`SP6.6` verification:** Verify the remaining textbook-summary-based clauses of `SP6.5` and `SP6.6` (outside the already-verified Motulsky & Brown, 2006 robust-fit clause) against printed text or primary papers before enforcing hard behavioural locks on them.
3. **Wave 5 (`R26.15`) — Exact noncentral-*t* vs. shifted central-*t* in Power Studio:** Decide how Power Studio displays Gelman & Carlin's shifted central-*t* Type S / exaggeration ratio alongside its existing exact noncentral-*t* power so users never see two subtly conflicting power numbers at small *df*.

---

## Feature Inventory by Product Area

### 0. Spec Graduation & Backlog Pruning
*Phase 0*

| Deliverable | Wave | Outcome |
|---|---|---|
| **Adopt the philosophy & wire contributor guidance** | **Phase 0** | Remove the draft *"do not reference"* banner from [`statistical-philosophy.md`](statistical-philosophy.md), add it to [`AGENTS.md`](../AGENTS.md) *Before You Start*, and triage the remaining unplaced rows in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) into [`ROADMAP.md`](ROADMAP.md), [`figure-design.md`](figure-design.md), [`interface-design.md`](interface-design.md), or declined status. |

---

### 1. Reproducibility Guard & Deliberate Defaults
*Requirements: `SP4.1`–`SP4.3`, `SP8.1`, `SP8.4`, `SP8.6`, `SP10.4` · Gaps: `SPD14`, `SPD15` · Decisions: 1, 6, 11, 12, 14, 15*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Explicit method & seed persistence (Reproducibility Guard)** | **2a** | Saved `.curvebook` files always record the exact statistical method, multiplicity adjustment, graph error-bar type, RMST horizon provenance, and resampling seed. Legacy projects migrate cleanly so **reopening** preserves stored results and executed methods across versions; **rerunning** unchanged analyses produces identical output on the same platform within a release and within documented tolerance across platforms. |
| **Welch-first unpaired comparisons** | **2b** | New unpaired two-group comparisons default to **Welch's *t* test**; new one-way ANOVAs default to a single primary **Welch's ANOVA** omnibus test (no competing twin omnibus *P* values). Student's *t*, ordinary ANOVA, and Brown–Forsythe + Welch stay one click away — equal-variance methods labelled as assuming equal variances, and Brown–Forsythe + Welch reserved for saved files or explicit sensitivity comparisons naming a primary test. |
| **FWER post-hoc defaults & full-family transparency** | **2b** | New post-hoc follow-up families default to family-wise error control matched to the question: **Games–Howell** (Welch ANOVA, noting approximate small-*n* control), **Tukey** (all pairs, ordinary ANOVA), **Dunnett** (vs. control), and **Holm–Bonferroni** (general families). Screening analyses (row-wise tests) and user-supplied *P*-value stacks keep their FDR default. Unadjusted results (stating expected false positives under the universal null) and FDR *q* values stay one choice away. Results always display every comparison in the family (never hiding non-significant pairs) and state family size, correction, and error rate controlled. |
| **"Why this default?" on-demand rationale** | **2b** | A compact, non-intrusive disclosure next to opinionated defaults (Welch, FWER, 95% CI bars) stating in plain English why CurveBook chose it, when it applies, and providing a copyable one-sentence rationale for peer reviewers. |

---

### 2. Estimation-First Results, Precision & Honest Reporting
*Requirements: `SP1.1`–`SP1.7`, `SP3.3`, `SP3.4`, `SP6.2`, `SP6.5`, `SP6.6`, `SP7.1`–`SP7.5`, `SP8.2`, `SP8.3` · Gaps: `SPD1`, `SPD2`, `SPD3`, `SPD5`, `SPD6`, `SPD7`, `SPD16` · Decisions: 2, 5, 7, 9, 11*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Diagnostics-only assumption checks (no pretest gate)** | **1** | Replace green `Pass` badges on non-rejecting normality and variance checks with a neutral `Info` (`"No violation detected"`) state so CurveBook never implies normality or equal variance is proven. Remove the `Violated` variance-pretest gate on Student's *t*. Assumption notes state the concrete statistical consequence for *this* result without naming a replacement test, exclusion, or transformation. |
| **Missing effect-size confidence intervals** | **1** | Add exact noncentral-*t* CIs for paired Cohen's *d*<sub>z</sub> and exact noncentral-*F* CIs for one-way ANOVA $\omega^2$ and Cohen's *f*. Saved projects reopen with stored result tabs intact; new and recalculated sheets include the additive CIs without changing existing point estimates. Audit effect-size labels so every standardised effect names its standardiser via subscripts (preferring Hedges' *g* at *n* < 20), bare `"±"` / `"error"` labels are eliminated, and `"small"/"medium"/"large"` labels never appear. |
| **Self-explaining Compact Letter Displays (CLD)** | **1** | Whenever compact letter displays are active on a graph or result table, generate a plain-English caption/legend and methods-report sentence stating the test, $\alpha$, and that means sharing a letter are not significantly different (never implying shared letters prove equality). |
| **Uncheckable assumptions & test-assumption documentation** | **1** | Add a structured **Uncheckable assumptions** block inside the Interpret/Details studio and Methods Report (never a result-sheet banner): experimental-unit independence, representative sampling, replicate level, and (for survival) follow-up extent (median follow-up, number at risk) and non-informative censoring. Clearly label paired nonparametric summaries (sample median of paired differences; symmetry assumption on Hodges–Lehmann intervals) and any asymptotic/normal reference-distribution approximations. |
| **Small-sample & unreachable-significance details** | **1** | When any group has *n* ≤ 5 independent observations, display one combined details-drawer note explaining imprecise variance/uncertainty, skew sensitivity of approximate *P* values (including Welch's), and small-sample exaggeration — without switching methods. On exact rank tests, note factually when the smallest attainable *P* value (after multiplicity adjustment) exceeds $\alpha$. |
| **Copy-only curve-fitting & transform honesty** | **1** | Audit AICc wording in results and Methods Reports so `"significant"` and `"reject"` never appear (using $\Delta\text{AIC}_c$, Akaike weights, and evidence ratios); ensure linearising transform presets (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard) are explicitly labelled **display-only**; report fixed parameters (*a priori*) separately from box-constrained estimation in fit summaries and Methods Reports (`SP6.2`). |
| **Uncertainty-driven display rounding (replaces `I6.10`)** | **2b** | Round displayed estimates to match 2 significant digits of their SE (CIs aligned to the estimate's decimal places; 3 significant digits fallback when no SE exists). **Replaces** [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10`'s current four-decimal *P*-value default with an adaptive schedule (`≥ 0.10` → 2 decimals, `[0.001, 0.10)` → 3 decimals, `[0.0001, 0.001)` → 4 decimals, `< 0.0001` floor), updating `I6.10` in the same change. Stored numbers, raw copy, and exports keep full floating-point precision. |
| **Fold-change ratio framing (`SPD16`)** | **2b** | Present log-scale positive group comparisons as **fold-change ratios with back-transformed asymmetric CIs** leading ahead of standardised metrics. |
| **Survival absolute measures & explicit RMST horizon (`SP1.7`, `SP3.2`)** | **2b** | Pair hazard ratios prominently with **median survival + CI** (when reached). When a user enables opt-in RMST on a **new** analysis, require an explicit user-supplied restriction horizon $\tau$ rather than silently deriving $\tau$ from the shortest cohort's max follow-up. Saved projects keep their previously derived $\tau$, clearly labelled as data-derived. |

---

### 3. Data-First Graphics & Unit-Honest Visuals
*Requirements: `SP2.1`–`SP2.4`, `SP3.6` · Gaps: `SPD13`, `R24.8` · Decisions: 8, 9*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Points + 95% CI default (and *n* ≤ 3 bar omission)** | **2b** | New column and grouped graphs default to individual data points overlaid with a **95% CI** (updating [`figure-design.md`](figure-design.md#4-honest-defaults) `F4.1`). In the *default* view only, groups with *n* ≤ 3 draw individual points with a mean/median mark and **no error bar** (a presentation choice, never overriding user-chosen SD/SEM/CI bars or altering saved figures). |
| **Nested-table unit-integrity guardrails (`R24.8`)** | **3** | Never compute or draw inferential error bars (SEM or CI) from technical replicates when a nested group has only *n* = 1 experimental unit — omit the inferential bar and raise a chart warning. Prevent box and violin plots from silently mixing unit-level summaries and technical-replicate distributions on the same axis; keep every group on one summary level (or draw raw unit points below the box/violin threshold) and state the summary level in warnings/legends. |
| **Generated unit-count legend line** | **3** | Automatically generate a concise legend/caption line for nested and multi-run figures stating the number of independent experimental units and measurements per unit, plus what the points, summary mark, and bars represent (e.g. `"n = 4 mice; points are wells; bars show 95% CI of unit means"`, adapting when the user names the experimental unit; Lord et al., 2020, p. 4). |
| **Individual trajectories for serial measurements** | **3** | Surface an easy **individual trajectories** ("spaghetti" / per-subject lines, and small-multiples option) view for serial/time-course measurements on the same subjects alongside or before group mean curves so differing peak times and curve shapes stay visible. |

---

### 4. Study Design, Provenance & Anti-Forking Guardrails
*Requirements: `SP3.1`, `SP3.2`, `SP3.5`, `SP3.6`, `SP3.7`, `SP5.1`–`SP5.3`, `SP7`, `SP8.1`, `SP8.5`, `SP10.4` · Gaps: `SPD9`, `SPD11`, `SPD12` · Decisions: 10, 13*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Required-only setup & explicit equivalence bounds (`SPD9`)** | **2b** | Prompt in-dialog *only* for inputs the selected method needs to run (e.g. subject matching for repeated measures, control group for Dunnett's test, bounds for TOST, horizon $\tau$ for RMST). For equivalence tests (TOST), remove the silent `±0.5` prefill, require explicit user-entered bounds (no stock `d = 0.2/0.5/0.8` presets), and add an optional **"Why these bounds?"** rationale field carried into results and Methods Reports. Remember user-supplied design answers and keep them editable; layout-based suggestions remain suggestions until accepted. |
| **Optional study provenance metadata (`SPD11`, `SP8.5`)** | **3** | Add three optional, non-blocking fields on analyses (unset by default): **Study intent** (`Pre-specified` / `Exploratory`), **Experimental unit** (e.g. *mouse, cage, dish, day*), and **Target estimand**. All flow into Results and Methods Reports — stating `"unspecified"` when omitted rather than assuming one, and clearly labelling exploratory *P* values as exploratory while still showing exact values. |
| **Pre-specified vs. data-driven ROC cutpoints (`SPD12`)** | **3** | Add an optional user-entered **pre-specified cutpoint** to ROC analysis (reporting sensitivity, specificity, PPV, NPV, and LR+ with CIs at that threshold). Label every data-selected threshold (including max Youden's *J*) as **data-driven / exploratory** regardless of sample size, and include a Details note on upward optimism bias when `min(n_cases, n_controls) ≤ 50`. |
| **Transparent data acts, exclusions & control-normalisation note** | **3** | Ensure Methods Reports separate missing counts from user exclusions (and nondetects where applicable), list **per-group exclusion reasons** (or state there were none), and record transforms/normalisations explicitly (what was divided by what). When a one-sample test against 100% runs on control-normalised data, show one quiet, dismissible note pointing out that control variation is absent and that raw-data comparison includes it. |
| **Independent-run / multi-experiment design workflow (`SP3.6`, `SP3.7`)** | **3** | Support combining independent runs without pseudoreplication: for crossed runs with technical wells, default to one summary value per run × condition blocked by run and show individual run contrasts beside the pooled estimate + CI; for independently assigned units within runs, retain units and block by run; for nested designs, use unit summaries or REML + Kenward–Roger (`SP3.7`). Report which runs contributed and what counts toward *n*; never pool technical wells as independent *n*; explicitly flag singular or unreliable mixed-model fits without auto-simplifying. |

---

### 5. Curve Fitting & Dose–Response Depth (`SP6`, Curve-Fitting Track)
*Requirements: `SP5.4`, `SP5.5`, `SP6.1`–`SP6.8` · Gaps: `SPD4`, `SPD10` · Roadmap: `R26.16`, `R26.17` · Decision: 3*

*Note: Waits for curve fitting to unpin; items touching provisional `SP6.5`/`SP6.6` clauses (outside the verified Motulsky & Brown, 2006 robust-fit clause) also wait on primary-source/printed-text verification before enforcing hard behavioural locks.*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **ROUT all-points comparison fit (`SPD4`)** | **4** | Whenever user-triggered ROUT `Eliminate` removes one or more points, keep the **all-points least-squares fit** one click away in the result sheet, report the observed shift in key parameter estimates and CIs in the Methods Report (leaving scientific importance to the user), and label the filtered fit as post-selection. |
| **Parameter uncertainty in pure robust fits (`SPD10`)** | **4** | Replace suppressed SEs/CIs in pure robust Cauchy nonlinear regression with either analytic **information-type / sandwich covariance** (Ritz et al., 2015, p. 7) or **design-matched residual bootstrap** (`r ≥ 10,000` with explicit recorded seed, resampling residuals rather than `(X, Y)` pairs so dose levels are preserved; Hesterberg, 2015, §§3.6, 5.1) — open method choice to settle before ticketing Wave 4. Model-comparison *F*/LRT/AICc remain explicitly disabled in robust mode (verified `SP6.6` clause; Motulsky & Brown, 2006). |
| **Dose–response numerical guardrails (`SP6.1`–`SP6.7`)** | **4** | Verify exact `X = 0` estimation on linear-X 4PL/5PL models (no silent fudge constant) with broken log-axis display; add **Sebaugh bend-point plateau check** (flagging incomplete 4PL curves lacking tested concentrations beyond both bend points); distinguish relative vs. absolute EC50/IC50 and 5PL location *c* vs. EC50; pair $R^2$ with residual SD ($s_{y\cdot x}$), residual plots, runs test, and severe correlation flags (`|r| > 0.99`) (*provisional `SP6.6` clauses verified before locking*). |
| **Direct curve parameter contrasts & pairwise curve comparisons (`R26.16`)** | **4** | Lead curve comparisons with the estimated parameter difference (`ΔLogEC50` + back-transformed fold-shift ratio, `ΔTop`, `Δk`) and its CI from the **joint global fit** (preferring profile-likelihood CIs, omitting invalid CIs on `Ambiguous` curves, noting non-parallelism when potency varies with response). For 3+ curves, add a pairwise-contrasts table (each vs. control or all pairs) with FWER control by default and family size/error rate stated. |
| **Two-stage independent-experiment curve comparison (`R26.17`)** | **4** | Fit one curve per independent experiment and extract a chosen parameter (`LogEC50`, `Emax`, `HillSlope`) into a linked Column or Paired/Blocked comparison where each experiment is *n* = 1 unit — comparing log parameters on the log scale and reporting geometric means and fold-change ratios with back-transformed asymmetric CIs, while flagging or excluding `Ambiguous` individual fits and recording every included/excluded curve. |

---

### 6. Planning Honesty & Fast-Follow Capabilities (Wave 5)
*Requirements: `SP5.4`, `SP11.1`, Virtue V7 · Gap: `SPD8` · Roadmap: `R26.12`, `R26.15` · Decision: 4*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Plain power label & planning-only wording (`SPD8`)** | **1** | Replace `"Achieved power"` in Power Studio with plain wording referencing the rounded whole sample size — e.g. **`"Power at n = 24"`** (dynamic with the actual rounded group *n*, or `"Power at n₁ = …, n₂ = …"` / `"Power at N = …"` for unequal/total designs; sitting beside `"Power at continuous N"`). Add a concise planning-only note pointing finished studies to CIs or equivalence tests; never compute post-hoc power from observed results. |
| **One-click sensitivity comparison (`R26.12`)** | **5 (Fast-Follow)** | On-demand, read-only side-by-side comparison panel launched from an existing result sheet across narrow, explicit pairs: (1) **with vs. without excluded points** (same estimand), (2) **parametric vs. nonparametric** (explicitly labelled as comparing *different* target estimands), and (3) **OLS vs. $1/Y^2$ weighted vs. robust Cauchy** curve fit. Aligns headline estimates, CIs, and *P* values, states whether each branch holds the estimand fixed or asks a different question, and displays branch convergence/variance failures gracefully beside an intact baseline. |
| **Type S error & exaggeration ratio in Power Studio (`R26.15`)** | **5 (Fast-Follow)** | Extend Power Studio (*t*-test families and simple linear regression slope first) to report **Type S error rate** and **exaggeration ratio** across a user-supplied external effect size or range (labelled `"assumed true effect (from outside this study)"`, never prefilled from a result sheet) with a companion curve and plain-English methods sentence. Uses Gelman & Carlin's deterministic shifted central-*t* integral validated against an independent `scipy` numerical-integration oracle (plus published normal-limit cases), and explicitly documents its relationship to Power Studio's existing **exact noncentral-*t* power** (especially at small *df*). |

---

### 7. Quiet, Actionable UX Sweep (`SP10`)
*Requirements: `SP10.1`–`SP10.4` · Aligns with [`interface-design.md`](interface-design.md#11-usability-guidelines-u1u12) `U1`–`U12`*

| Feature | Wave | User-Facing Functionality |
|---|---|---|
| **Result-sheet banner & copy quietness sweep** | **1 (initial) & 3 (final pass)** | Sweep result-sheet banners, warnings, and tooltips across analyses so universal caveats stay in the Interpret/Details studio or Methods Report, every result-sheet notice is one plain, actionable, dismissible, non-blocking sentence (no `"you should"`, `"be careful"`, or exclamation marks), user choices (Student's *t*, SD bars, stars) are treated neutrally, and S-value (surprisal) stays clearly distinct from Type S error (sign) in copy and formatting. |

---

## Phased Delivery Summary

| Wave | Included Scope | Risk & Compatibility Profile |
|---|---|---|
| **Phase 0: Spec Graduation** | Adopt [`statistical-philosophy.md`](statistical-philosophy.md), link in [`AGENTS.md`](../AGENTS.md), prune [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported). | Docs only. |
| **Wave 1: Honesty, Wording & Missing CIs** | Diagnostics-only assumption checklists (`SPD3`, `SPD5`), missing CIs for *d*<sub>z</sub>/$\omega^2$/Cohen's *f* (`SPD7`), CLD captions (`SPD6`), uncheckable assumptions (`SPD2`), *n* ≤ 5 & unreachable-$\alpha$ details (`SP7.5`), Power Studio `"Power at n = …"` wording (`SPD8`), copy-only curve-fitting/transform honesty (AICc wording, display-only linearising transforms, fixed vs. bounds), and initial `SP10` quietness pass. | **No schema migration; stored numbers and executed methods never change.** Reopened projects keep saved result tabs verbatim; newly computed/recalculated sheets receive additive CIs, captions, and details notes. |
| **Wave 2a: Reproducibility Guard** | Explicit method, multiplicity, error-bar, RMST-$\tau$ provenance, and resampling-seed persistence + legacy migration (`SP4.3`, `SP8.1`, decision 15). | Isolated schema foundation; ships and bakes independently before any defaults move. |
| **Wave 2b: Defaults, Precision & Ratios** | Welch *t* & Welch-only ANOVA (`SPD14`), FWER post-hoc (`SPD15`), Points + 95% CI / *n* ≤ 3 graph default (`SPD13`), explicit TOST bounds + reason (`SPD9`), explicit RMST horizon $\tau$ + median survival pairing (`SP1.7`, `SP3.2`), SE-driven display rounding + **`I6.10` update** (`SPD1`), fold-change ratios (`SPD16`), and `"Why this default?"` disclosures (`SP10.4`). | Affects **new** analyses and **new** graphs only; saved projects reopen unchanged via Wave 2a. |
| **Wave 3: Design Provenance & Unit Integrity** | Optional study intent / experimental unit / estimand (`SPD11`, `SP8.5`), ROC pre-specified cutpoint & exploratory label (`SPD12`), per-group exclusion reasons & control-normalisation note (`SPA18`), nested-table *n* = 1 / mixed-level guardrails (`R24.8`), **generated unit-count legend line**, independent-run blocked workflow (`SP3.6`, `SP3.7`), serial individual trajectories (`SP2.4`), and final `SP10` quietness pass. | Core bench-design workflows and provenance; fixes active nested-graph and ROC cutpoint hazards. |
| **Wave 4: Curve Fitting & Dose–Response** | ROUT all-points comparison (`SPD4`), pure-robust parameter CIs (`SPD10`, sandwich vs. residual bootstrap), exact `X = 0` & Sebaugh bend-point diagnostics (`SP6`), direct curve parameter contrasts & pairwise comparisons (`R26.16`), and two-stage independent-experiment curve comparison (`R26.17`). | Decoupled behind curve-fitting unpinning (and source verification for provisional `SP6.5`/`SP6.6` clauses). |
| **Wave 5: Fast-Follow Capabilities** | One-click sensitivity comparison (`R26.12`) and Power Studio Type S / exaggeration ratio design analysis (`R26.15`). | Net-new flagship features with dedicated UI and verification work; deferred slightly so Waves 1–3 land quickly. |

---

## Explicitly Out of Initial Scope (Deferred Backlog)

Valuable ideas from [`ROADMAP.md`](ROADMAP.md) and [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) intentionally parked outside Phase 0–Wave 5 so the initial rollout stays focused:

| Category | Deferred Features / Ideas |
|---|---|
| **Additional robust & nonparametric methods** | Trimmed means & Yuen's test (`R26.13`); robust spread ($S_n$, $Q_n$, MAD), Harrell–Davis quantiles, and decile shift function (`R26.14`); Common Language Effect Size; Hedges' $g_{av}$ / Glass's $\Delta$. |
| **Domain-specific pharmacology & clinical workflows** | GPCR ligand-bias workflow (`R26.18`, IUPHAR Review 32); native left-censored nondetect (`<DL`) cell values and censored summaries/tests (`SPA27`); per-subject serial summary-measure extractor (AUC/$C_{\max}$/$T_{\max}$/slope table); E-value sensitivity for contingency relative risk; Model II (standardized major axis) regression; transform-both-sides Box–Cox and benchmark dose (BMD) / no-effect curve test. |
| **Dedicated visualisations & gallery presets** | SuperPlot dedicated gallery preset; estimation plot as suggested default graph for two-group/paired comparisons; equivalence plot (90% + 95% CIs vs. bounds); compatibility / surprisal curves; cumulative-event ("going up") survival plots & right-tail X-axis curtailment; contingency probability plots. |
| **Extended reporting & planning** | Full ARRIVE 2.0 checklist wizard and automatic import of randomisation/power records into downstream Methods Reports; nested-design power planning (units vs. cells trade-off); Bayesian proportion credible interval; JZS Bayes factor large-*n* (> 5,000) stress coverage. |
| **Public website promotion** | Publishing the tucked-away philosophy statement / manifesto drafts from [`drafts/statistical-philosophy/`](drafts/statistical-philosophy/README.md) and [`statistics-philosophy-statement.md`](statistics-philosophy-statement.md). |

---

## Verification Strategy (High-Level)

Every wave is verified along four dimensions (per [`AGENTS.md`](../AGENTS.md) and [`ci.md`](ci.md)):

1. **Numerical oracles (`D1`):** Independent R / `scipy` / published oracles and degenerate edge-case tests (`NaN`, `±Inf`, ties, zero variance, tiny *n*, singular fits) for every new estimator, CI, and design-analysis quantity — including independent `scipy` numerical integration for `R26.15`'s shifted central-*t* integral alongside documented comparison with Power Studio's exact noncentral-*t* power.
2. **Reopening vs. rerunning regression fixtures:** Saved legacy `.curvebook` fixtures verified to reopen with identical stored methods, figures, and numbers; v13+ files verified to rerun identically on the same platform within a release (and within documented tolerance across platforms), including fixed-seed resampling.
3. **Human-path GUI workflows & accessibility:** Five-stage `WorkflowRun` tests plus screenshot + AccessKit inspection (`ui_screenshot` / `ui_inspect`) for every new dialog, disclosure, sensitivity panel, and default graph change, checked against `U1`–`U12` and `I9.1`–`I9.5`.
4. **Runtime output assertions & existing `xtask` gates:**
   - **Behavioural output tests** in crate suites execute real analyses and assert on generated result checklists (`Info` rather than `Pass` on non-rejecting assumption checks), cell labels (no `"small/medium/large"` effect labels), and methods-report prose (no `"significant"` in AICc output).
   - **Static repository-file checks** never go into crate test suites ([`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)) and never add a new `xtask` subcommand without maintainer approval (`AGENTS.md §3`); any static copy/hygiene scan is folded into an existing `cargo xtask` gate (`brands`, `policy`, `citations`, or `docs-site`) alongside generated command/UI registries and JSON schemas.
