# Feature Specification 01 — Scientific Correctness & Transparent Reporting

> **Status:** Engineering-ready specification (Tier 3 internal spec).
> **Scope:** Pillar 1 of CurveBook — statistical correctness, estimation-first uncertainty reporting, assumption & omission transparency, diagnostic data contracts, reproducible planning/simulation, and figure–analysis provenance integrity across **98 committed unique capabilities** (**31 Before 1.0 (`Pre-1.0`)** requirements [`14` Release Blockers + `17` Freeze Foundations] + **67 After 1.0 (`1.x`)** committed enhancements).
> **Normative language:** **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY** follow RFC 2119 / RFC 8174.

---

## 1. Overview & Scientific Rationale

Scientific correctness and transparent reporting form Pillar 1 of CurveBook because every downstream convenience — fast data entry, publication layouts, batch automation, and `.pzfx` / `.prism` file interoperability — loses scientific value if an analysis silently drops uncertainty, hides omitted observations, mislabels a spread metric, or alters saved interpretations on reopen. Per the binary release-scope policy in [`README.md`](README.md), every capability in this specification is assigned strictly to **Before 1.0** (`Pre-1.0`) or **After 1.0** (`1.x`).

Experimental bench scientists work primarily with small, noisy datasets (*n* = 3–12 independent units per condition) across paired, blocked, nested, factorial, dose–response, survival, and diagnostic designs. In small-sample science, three failure modes dominate published errors:
1. **Unreported uncertainty and denominator ambiguity:** reporting point estimates without confidence intervals (CIs) or standard errors (SEs), leaving undefined intervals silently blank, or conflating technical replicates with independent experimental units.
2. **Hidden analytic decisions and silent data loss:** silently averaging tied predictors, dropping missing or invalid rows without counts, gating hypothesis tests on preliminary normality/variance tests, or showing only significant comparisons from a larger family.
3. **Disconnected visual and numerical claims:** displaying bar charts clipped away from zero, plotting curves past observed support without visual demarcation, or annotating significance stars without naming the test, multiplicity adjustment, and family accounting.

### Scope Summary

| Release Scope | Capabilities | Focus |
|---|---:|---|
| **Before 1.0 (`Pre-1.0`)** — Workstreams A1–A7 | **31** *(14 Blockers, 17 Foundations)* | Freeze-critical correctness bugs (`km.rs:355`, apparent vs. external logistic ROC AUC), missing CIs/SEs/dfs, model-appropriate residual definitions & `Residuals` tabs, survival accounting, linear/nonlinear fit honesty (saturation, exact fits and numerical resolution), unified SE-aware precision, and prospective power unequal allocation & seeds. *(Diagnostic plot rendering/gallery exposure [`FIG-A5`, `FIG-B15`], visual figure defaults, live brackets/CLDs, omission banners, and `GraphSheet` freezing are canonically owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md).)* |
| **After 1.0 (`1.x`)** — Workstreams B1–B8 | **67** | Integrated `SP5.4` manual-exclusion sensitivity comparison (`R26.12`), exact small-sample nonparametric *P*-values, ANOVA/mixed-model means & effect sizes, Deming/GLM/ROC/Cox reporting depth (including Cox scaled Schoenfeld residuals table `SC-B6.7` aligned with `03` `FIG-B15`), nonlinear QC & correlation matrices, multivariate scaling/loadings/seeds, additive 2D MDE, nested power tables & `"AchievedPower"` scalar-key/rounding-note cleanup (`SC-B7.11`), diagnostic figure parity, and live-linked result/equation annotations. *(Algebraically redundant `1/HR` reciprocal ratios are declined per [`boundaries-and-non-goals.md` §3.5](boundaries-and-non-goals.md#35-not-an-estimator-proliferation-or-legacy-quirk-museum).)* |
| **Total** | **98** | Complete Pillar 1 specification implementable standalone without external reference notes. |

### Already Shipped on `main` (Verified)

The following items previously drafted under `Before 1.0` are verified shipped on `main` and have been removed from pending `Before 1.0` counts:
- **Kruskal–Wallis `MultiplicityMethod::None` skips Dunn post-hoc comparisons** *(formerly `SC-A2.2`)*: shipped in PR `#763` (`40e0aa218`, `crates/stats-anova/src/sheet/one_way/mod.rs`).
- **`plot_function_only` emits `FitStatus::NotFitted` (never `"Converged"`)** *(formerly `SC-A4.7`)*: shipped in PR `#763` (`40e0aa218`, `crates/fit-models/src/error.rs:26`, `crates/fit/src/solver/fit.rs`).
- **Core `"Power at n = ..."` wording & `POWER_PLANNING_ONLY_NOTE` (`SPD8`)** *(formerly `SC-A7.1`)*: shipped and tested across `crates/stats-power/src/power/mod.rs:532-558` and desktop Power Studio; only the minor remaining cleanup (clarifying prospective power and integer rounding under the R39.31 compatibility contract) is tracked under `After 1.0` (`SC-B7.11`).
- **Contingency `"Wilson-Brown"` -> `"Wilson score"` UI label**: shipped in PR `#763` (`40e0aa218`, `crates/ui-egui/src/egui_shell/stats_modals/contingency.rs:206,376`).

---

## 2. Philosophy Positions, Defaults & Explicit Boundaries

This specification implements CurveBook's adopted [Statistical Philosophy](../statistical-philosophy.md) (`SP1`–`SP11`, `SPA1`–`SPA28`), [Design Philosophy](../design-philosophy.md) (`DP1`–`DP7`, specifically `DP2.5` / `U13`), and [Visualisation Philosophy](../visualisation-philosophy.md) (`VP1`–`VP8`, `F4.*`, `F5.*`).

### 2.1 Binding Positions & Deliberate Defaults

1. **One defensible default per scientific question (`SP4`, `DP2.5`, `U13`).** CurveBook MUST choose one documented, literature-backed default per analytical question (registered in `ALL_STATISTICAL_DEFAULT_RATIONALES` in `crates/doc/src/analysis/assumptions.rs` per `SP4.1`) and expose alternatives only when they answer a meaningfully different scientific question or encode an explicit structural assumption:
   - Unpaired mean comparisons default to **Welch's *t*-test** and single-omnibus **Welch's ANOVA** (`SP4.2`; Student's *t* and ordinary ANOVA remain one choice away, labelled as assuming equal variances).
   - Classical repeated-measures ANOVA defaults to **Greenhouse–Geisser** $\hat{\varepsilon}$ degrees-of-freedom adjustment (`SP4.4`; Huynh–Feldt, uncorrected spherical *F*, and REML mixed models stay one choice away).
   - Post-hoc multiple comparisons default to **family-wise error control (FWER)** matched to the omnibus design (`SP8.4`): Games–Howell (all pairs) and Holm-adjusted Welch (vs. control) after Welch ANOVA; Tukey–Kramer / Dunnett when equal variances are explicitly assumed; Holm–Bonferroni for Kaplan–Meier pairwise comparisons with $\ge 3$ cohorts (`SPD15`); Benjamini–Hochberg FDR for row-wise screening and *P*-value stacks.
   - Linear mixed-effects models default to **REML** with **Kenward–Roger** small-sample fixed-effect inference (`SP3.7`).
   - New column, grouped, and nested graphs default to individual observations (deterministic beeswarm) with a mean crossbar and 95% CI, omitting the default 95% CI bar at *n* ≤ 3 without overriding user choices (`SP2.2`, `F4.1`, `VP4.5`).
   - New nonlinear fits default to asymmetrical **profile-likelihood CIs** (`SP6.8`), **log-scale parameterisation** for positive lognormal potency parameters (`SP6.1`), and exact dose `0` retention (`SP6.7`).
2. **Estimation first, numeric *P*-values second (`SP1`, `I6.10`).** Every primary inferential estimate MUST be accompanied by its uncertainty (CI and/or SE) and applicable *n*; raw measurement units lead, explicitly subscripted standardized effects follow, and *P*-values appear numerically (never threshold-only or `0.0000`; floor `< 0.0001` under default `FourDecimal`).
3. **Nothing happens to the data unless the user acts (`SP5`).** Outliers are flagged as candidates (`SP5.5`); exclusions, normalisations, and transformations MUST be explicit recorded user acts (`SP5.1`, `SP5.3`), with full missing/excluded/censored/invalid accounting (`SP5.2`).
4. **Saved-project invariance (`SP4.3`, `F2.11`).** Changing any default or adding new diagnostic tables MUST apply only to newly created analyses/graphs or explicit user reruns. Reopening an existing `.curvebook` project MUST preserve its stored method, parameters, checklist statuses, and results identically.
5. **Restraint on complexity (`DP2.5`, `U13`).** Automated correctness disclosures (per-group descriptive summaries in ANOVA/*t*-tests, replicates lack-of-fit when replicates exist, null log-likelihoods, omission counts, and undefined-estimate explanations) MUST be emitted automatically without adding toggles to primary dialogs. Specialist options (profile vs. Wald CI switch, interaction builders, distance matrices, variance-component power inputs) belong in staged `Advanced` / secondary sections with zero visual cost to routine workflows (`DP2.4`).

### 2.2 Explicit Non-Goals & Prohibited Practices

CurveBook **MUST NOT** implement or reintroduce any of the following practices (`SPA1`–`SPA28`):
- **No preliminary normality or variance pass/fail gates (`SP3.3`, `SP3.4`, `SPA12`):** `ChecklistStatus::Pass` is retired before `v1.0.0` via `#[serde(alias = "Pass")]` on `ChecklistStatus::Info` (`SPD3`); assumption checks MUST NEVER emit pass/fail verdicts, prescribe a replacement test/transform/exclusion, or auto-switch between parametric and nonparametric tests.
- **No hiding non-significant results or adjusted *P*-values (`SP8.6`, `SPA14`):** Multi-comparison result sheets MUST report every contrast in the family and MUST NOT provide a filter that hides non-significant rows. Figures MAY show a user-selected subset only with a displayed count against the planned family (or an explicit unknown denominator) and a caption stating the selection rule. CurveBook MUST NOT select a subset by default (`SPD19`).
- **No post-hoc (observed) power (`SP11.1`, `SPA15`):** CurveBook MUST NOT compute power, Type S error, or exaggeration ratio from an analysis's own observed effect size or label integer-rounded planning power `"Achieved power"` (`SPD8`).
- **No desktop clutter from obsolete/superseded interval or stepwise methods (`DP2.5`, `SP4`, `SP8.4`):** Do NOT promote asymptotic Wald/Katz/Woolf contingency intervals over Baptista–Pike, Koopman, and Newcombe score intervals, and do NOT promote non-FWER stepwise range procedures (Student–Newman–Keuls, Duncan) onto primary desktop post-hoc pickers (retained only as explicit opt-in / legacy compatibility variants where already serialized).
- **No silent data fabrication or destructive normalization (`SP5`, `SP6.5`, `SP6.7`, `SPA18`, `SPA21`, `SPA22`, `SPA27`):** Never add arbitrary constants to dose `0`, never substitute fixed fractions for nondetects, never fit nonlinear parameters from linearising transforms (Lineweaver–Burk, Scatchard, Eadie–Hofstee), and never label standardized effect sizes `"small"`, `"medium"`, or `"large"` (`SP1.3`, `SPA17`).
- **No misleading AICc probability wording (`SP6.6`):** Never describe Akaike weights as `"probability that the model is correct"` and never use `"statistically significant"` or `"reject"` in AICc comparisons.

---

## 3. Before 1.0 (`Pre-1.0`) Freeze-Critical Requirements (31 Capabilities)

Every Before 1.0 (`Pre-1.0`) requirement MUST satisfy `AGENTS.md` §1 (`D1` citation + degenerate edge-case handling + independent oracle verification, zero `unsafe`, zero panics) and `SP4.3` (saved projects reopen identically). Strictly binary **Before 1.0** vs. **After 1.0** scope applies with zero calendar or effort estimates; each item below is classified by **Delivery Role** (`Blocker` = active statistical/reporting bug or missing primary uncertainty that blocks `1.0`; `Foundation` = schema, default, or diagnostic foundation frozen before `1.0`), code-verified **Current State** (`missing` / `partial`), and **Roadmap ID** (`R<m>.<n>` or `new`).

### Before 1.0 — Delivery Inventory (14 Blockers, 17 Foundations)

> **Release evidence.** The [R39 queue](../ROADMAP.md#scientific-and-desktop-foundations-r39) owns these requirements. Recheck the audit observations against the claim base. Record verified behaviour separately from remaining work.

| ID | Workstream | Summary *(with code-audit pointers where helpful)* | Delivery Role | Current State | Delivery item |
|---|---|---|---|---|---|
| `SC-A1.1` | A1 | 2×2 interaction contrast with SE, CI, *t*, df, and *P* | `Foundation` | `missing` | [R39.14](../ROADMAP.md#r3914-report-factorial-cells-and-contrasts) |
| `SC-A1.2` | A1 | Automatic `Group Descriptives` tab across all ANOVA variants | `Foundation` | `missing` | [R39.14](../ROADMAP.md#r3914-report-factorial-cells-and-contrasts) |
| `SC-A1.3` | A1 | Per-group descriptives & subject-ID pairing integrity in two-group tests | `Blocker` | `partial` | [R39.8](../ROADMAP.md#r398-bind-pairs-to-subjects) |
| `SC-A1.4` | A1 | Per-row SE & marginal CI in `MultipleRowTTests` *(lognormal/ratio CI exists at `bland_altman.rs:261-265`; standard parametric SE & CI missing)* | `Blocker` | `partial` | [R39.9](../ROADMAP.md#r399-report-individual-row-contrasts) |
| `SC-A1.5` | A1 | Pearson & Spearman correlation CIs in pairwise & matrix sheets | `Blocker` | `partial` | [R39.10](../ROADMAP.md#r3910-explain-correlation-intervals) |
| `SC-A1.6` | A1 | Name constant (zero-variance) variables explicitly in correlation | `Foundation` | `missing` | [R39.10](../ROADMAP.md#r3910-explain-correlation-intervals) |
| `SC-A1.7` | A1 | Explicit `SP10.3` explanations for undefined contingency effect-size CIs | `Blocker` | `missing` | [R39.11](../ROADMAP.md#r3911-validate-categorical-hypotheses) |
| `SC-A1.8` | A1 | Explicit notes for undefined geometric and harmonic means | `Foundation` | `partial` | [R39.12](../ROADMAP.md#r3912-explain-undefined-means-and-tied-abscissae) |
| `SC-A1.9` | A1 | Explicit factual notice when AUC averages repeated/tied *X* values | `Blocker` | `partial` | [R39.12](../ROADMAP.md#r3912-explain-undefined-means-and-tied-abscissae) |
| `SC-A1.10` | A1 | Logistic ROC AUC: apparent in-sample AUC (omit inferential CI & *P*) vs. external DeLong + constant-prob `None` CI | `Blocker` | `partial` | [R39.13](../ROADMAP.md#r3913-separate-apparent-and-external-roc-evidence) |
| `SC-A2.1` | A2 | Consistent Greenhouse–Geisser $\hat{\varepsilon}$ & adjusted df in 2-/3-way RM ANOVA *(see A2 multiplicity note below)* | `Blocker` | `partial` | [R39.15](../ROADMAP.md#r3915-check-repeated-measures-and-multiplicity) |
| `SC-A3.1` | A3 | Application-wide Cole (2015) SE-aware & significant-digit rounding preference | `Foundation` | `partial` | [R39.16](../ROADMAP.md#r3916-format-results-without-changing-values) |
| `SC-A3.2` | A3 | Application-wide unified `PValueFormat` preference across all result sheets | `Foundation` | `partial` | [R39.16](../ROADMAP.md#r3916-format-results-without-changing-values) |
| `SC-A4.1` | A4 | Ordinary linear regression unconditional slope *F* numerator/denominator df | `Blocker` | `partial` | [R39.17](../ROADMAP.md#r3917-complete-linear-regression-reporting) |
| `SC-A4.2` | A4 | Ordinary linear regression unconditional analyzed/omitted/excluded counts | `Foundation` | `partial` | [R39.17](../ROADMAP.md#r3917-complete-linear-regression-reporting) |
| `SC-A4.3` | A4 | Ordinary linear regression fitted equation & Y-intercept $(1-\alpha)$ CI | `Blocker` | `partial` | [R39.17](../ROADMAP.md#r3917-complete-linear-regression-reporting) |
| `SC-A4.4` | A4 | Omit invalid confidence/prediction bands on ambiguous/perfect (incl. `df > 0, SSE = 0`)/robust/constrained fits | `Blocker` | `partial` | [R39.18](../ROADMAP.md#r3918-handle-perfect-and-unsupported-fits) |
| `SC-A4.5` | A4 | Back-transformed $K_i$ with asymmetric CI for `one_site_fit_ki` | `Foundation` | `partial` | [R39.19](../ROADMAP.md#r3919-report-inhibition-constants-on-their-natural-scale) |
| `SC-A4.6` | A4 | Distinguish saturated, exact, near-exact and underdetermined fits. Explain unsupported inference across outputs. | `Blocker` | `partial` | [R39.18](../ROADMAP.md#r3918-handle-perfect-and-unsupported-fits) |
| `SC-A5.1` | A5 | Model-appropriate residual definitions & Shapiro–Wilk calibration caveats across *t*-tests, ANOVA, RM/REML & GLMs | `Blocker` | `partial` | [R39.20](../ROADMAP.md#r3920-define-model-specific-residuals) |
| `SC-A5.2` | A5 | Structured `Residuals` result tab computation across one-way & factorial ANOVA *(table/data owned by `01`; plots owned by `03` `FIG-A5`)* | `Foundation` | `partial` | [R39.21](../ROADMAP.md#r3921-bind-residual-tables-and-quantiles) |
| `SC-A5.3` | A5 | Residual Normal Q–Q Blom quantile & quartile/identity reference-line contract *(rendering owned by `03` `FIG-A5`)* | `Foundation` | `partial` | [R39.21](../ROADMAP.md#r3921-bind-residual-tables-and-quantiles) |
| `SC-A5.4` | A5 | `ActualVsPredictedPlot` residual/predicted diagnostic data & `ResultSheet` binding contract *(rendering & gallery exposure owned by `03` `FIG-A5`)* | `Foundation` | `partial` | [R39.22](../ROADMAP.md#r3922-expose-diagnostic-coordinates) |
| `SC-A5.5` | A5 | `HomoscedasticityPlot` residual/predicted diagnostic data & `ResultSheet` binding contract *(rendering & gallery exposure owned by `03` `FIG-A5`)* | `Foundation` | `partial` | [R39.22](../ROADMAP.md#r3922-expose-diagnostic-coordinates) |
| `SC-A6.1` | A6 | KM Greenwood SE & deliberate `None` boundary CI at $S(t) \in \{0, 1\}$ *(`survival/sheet/mod.rs:363-395` masks display CIs; `km.rs:355` still emits `(0.0, 0.0)`/`(1.0, 1.0)` on `KaplanMeierStep` & omits `Greenwood SE`)* | `Blocker` | `partial` | [R39.24](../ROADMAP.md#r3924-report-survival-boundaries-and-counts) |
| `SC-A6.2` | A6 | KM per-time `Censored` ($c_i$) column alongside `At Risk` and `Events` | `Foundation` | `partial` | [R39.24](../ROADMAP.md#r3924-report-survival-boundaries-and-counts) |
| `SC-A6.3` | A6 | Survival table scale & orientation parity (`Fraction`/`Percent` × `Survival`/`Event`) | `Foundation` | `missing` | [R39.24](../ROADMAP.md#r3924-report-survival-boundaries-and-counts) |
| `SC-A6.4` | A6 | Custom text & numeric `event_code`/`censored_code` across survival & Cox | `Foundation` | `partial` | [R39.23](../ROADMAP.md#r3923-account-for-survival-inputs) |
| `SC-A6.5` | A6 | Explicit accounting of blank rows & impossible negative survival times ($t < 0$) | `Blocker` | `partial` | [R39.23](../ROADMAP.md#r3923-account-for-survival-inputs) |
| `SC-A7.1` | A7 | Desktop Power Studio unequal allocation ratio with single pooled SD | `Foundation` | `partial` | [R39.25](../ROADMAP.md#r3925-plan-unequal-allocations) |
| `SC-A7.2` | A7 | Explicit reproducible `seed: u64` across XY, Column & headless-only 2×2 simulations | `Foundation` | `partial` | [R39.26](../ROADMAP.md#r3926-reproduce-simulated-tables) |

> **Code-verified cross-cutting Workstream A2 / `R39.15` status notes (not double-counted above):**
> - **KM Holm default (`SPD15`, tracked under Workstream A2):** `crates/doc/src/analysis/survival_defaults.rs:105` (`SurvivalAnalysisSpec::default_km_multiplicity_method`, wired in `crates/ui-state` and `crates/engine`) **already defaults** Kaplan–Meier ($\ge 3$ cohorts) to `MultiplicityMethod::HolmBonferroni` (`Current State: shipped-verify` — verify & close `SPD15` doc note). Remaining Workstream A2 multiplicity work is narrowed strictly to exposing `BenjaminiYekutieliFdr` in the desktop survival dialog (`R39.15`) and verifying `MultiplicitySpec::default()`.
> - **Contingency `expected_proportions` (`R39.11`):** `crates/ui-egui/src/interaction/text_fields.rs:76,85` already wires `analyze.expected_proportions` and `edit.contingency.expected_proportions` text widgets (`Current State: partial` — verify counts vs. percentages entry and validation in the desktop contingency modal, `R39.11`).

### Workstream A1 — Descriptive & Inferential Uncertainty Completeness (10 Capabilities)

#### SC-A1.1: 2×2 Interaction Contrast with Confidence Interval (`SP1.1`, `SP1.4`)
- **Requirement:** Every 2×2 factorial ANOVA (ordinary between-subjects, repeated-measures, and REML mixed-effects) MUST report the estimated 2×2 interaction contrast (difference of differences) with its SE, $(1-\alpha)$ CI, *t*-ratio, df, and numeric *P*-value alongside the interaction *F*-test.
- **Definition & Formula:** For factors $A \in \{a_1, a_2\}$ and $B \in \{b_1, b_2\}$ with cell means $\bar{y}_{ij}$ (or REML EMMs $\hat{\mu}_{ij}$):
  $$\hat{\delta}_{\text{int}} = (\bar{y}_{22} - \bar{y}_{21}) - (\bar{y}_{12} - \bar{y}_{11})$$
  - *Ordinary 2×2 between-subjects:* $\text{SE}(\hat{\delta}_{\text{int}}) = \sqrt{\text{MS}_{\text{err}}\!\left(\frac{1}{n_{11}} + \frac{1}{n_{12}} + \frac{1}{n_{21}} + \frac{1}{n_{22}}\right)}$, $\nu = \text{df}_{\text{err}}$, $\text{CI} = \hat{\delta}_{\text{int}} \pm t_{\alpha/2,\nu}\,\text{SE}(\hat{\delta}_{\text{int}})$, satisfying $t^2 = F_{\text{int}}$ identically.
  - *Repeated-measures / REML mixed:* $\hat{\delta}_{\text{int}} = c^\top \hat{\beta}$ with $\text{SE} = \sqrt{c^\top \widehat{\operatorname{Cov}}(\hat{\beta})\, c}$ and Kenward–Roger (or Satterthwaite) $\nu$; for complete two-within-subject RM designs, $\hat{\delta}_{\text{int}}$ equals the mean of per-subject differences of differences $d_s = (y_{s,22} - y_{s,21}) - (y_{s,12} - y_{s,11})$ with $\nu = n_{\text{subj}} - 1$.
  - Report contrast direction explicitly (`(A2 − A1) at B2 minus (A2 − A1) at B1`).
- **Citation:** Maxwell, Delaney & Kelley (2017), *Designing Experiments and Analyzing Data* (3rd ed.), Ch. 7; Gelman & Stern (2006).
- **Degenerate Edge Cases:** Empty cell ($n_{ij} = 0$) -> omit interaction contrast and emit explicit note (`SP10.3`); $\text{df}_{\text{err}} = 0$ (no replication) or $\text{MS}_{\text{err}} = 0$ (zero residual variance) -> report $\hat{\delta}_{\text{int}}$ and mark SE/CI/P as undefined with explanation; non-finite input -> rejected by finite-input guard (`StatsError`).

#### SC-A1.2: Automatic Per-Group Descriptive Statistics Across All ANOVA Variants (`SP1.1`, `SP1.2`, `SP5.2`, `DP2.5`)
- **Requirement:** Every ANOVA variant (ordinary one-way, Welch, Brown–Forsythe & Welch, RM one-way, Kruskal–Wallis, Friedman, two-way, three-way, *N*-way GLM, nested, ANCOVA, and REML mixed) MUST automatically emit a `Group Descriptives` result tab reporting per-group/cell *n* (analyzed), missing/excluded count, mean, sample SD, and median — with zero added dialog toggle.
- **Definition:** Mean and sample SD ($n-1$) via Neumaier compensated two-pass summation (`curvebook-math::sum`); median via Hyndman–Fan Type-6; spread columns explicitly labelled `SD (data spread)` (`SP1.2`).
- **Citation:** Krzywinski & Altman (2013a); Hyndman & Fan (1996); Percie du Sert et al. (2020).
- **Degenerate Edge Cases:** $n = 0$ -> report `n = 0`, blank/omitted mean/SD/median with note; $n = 1$ -> report mean and median, omit SD with `"Undefined (n < 2)"`; zero variance -> `SD = 0`; summary-only `(Mean, SD, n)` input -> report supplied `Mean`, `SD`, `n`, and mark `Median` as `"Unavailable (summary-only input)"`.

#### SC-A1.3: Per-Group Descriptive Statistics & Pairing Integrity Alongside Two-Group Tests (`SP1.1`, `SP1.2`, `SP3.1`, `SP5.2`)
- **Requirement:** Every two-group parametric and nonparametric test (Welch *t*, Student *t*, paired *t*, ratio paired *t*, lognormal unpaired/Welch *t*, Mann–Whitney *U*, Wilcoxon signed-rank, paired sign test, Kolmogorov–Smirnov two-sample) MUST emit a per-group descriptive table listing *n*, missing/excluded counts, mean, sample SD, and median.
  - **Paired & Subject-ID integrity (`SP3.1`, `VP4.7`):** Paired tests MUST match strictly by explicit subject-ID column when present (or row index on paired `Column` tables), report *n* of complete pairs alongside unmatched counts per column, explicitly state subtraction direction (`Group B − Group A` or `Group A − Group B` matching the configured contrast), and report both per-group summaries on complete pairs and the mean/SD/median of within-pair differences (or geometric mean ratio for ratio paired *t*).
- **Citation:** Weissgerber et al. (2015); Krzywinski & Altman (2014a); Fay & Proschan (2010).
- **Degenerate Edge Cases:** Unmatched rows in paired table -> exclude from paired test, count explicitly in `Unmatched rows omitted`; 0 complete pairs -> typed `StatsError::InsufficientSampleSize`; constant differences ($s_d = 0$) -> report difference and `SD = 0`, omit *t*/*P*/CI with explicit note.

#### SC-A1.4: Per-Row SE and CI in Multiple Row *t*-Tests (`SP1.1`, `SPD7`)
- **Requirement:** `MultipleRowTTests` MUST include a per-row `SE of difference` column and marginal `(1 − α)` CI lower/upper columns (`CI lower (marginal)`, `CI upper (marginal)`, labelled marginal per `SP8.6`) alongside each row's difference (or back-transformed geometric mean ratio and asymmetric CI for lognormal/ratio modes), *t*-ratio, df, raw *P*, and adjusted *P*/*q*.
- **Definition:** Unpaired Welch $\text{SE} = \sqrt{s_1^2/n_1 + s_2^2/n_2}$ with Welch–Satterthwaite $\nu$; Student pooled $\text{SE} = s_p\sqrt{1/n_1 + 1/n_2}$ with $\nu = n_1 + n_2 - 2$; paired $\text{SE} = s_d/\sqrt{n_{\text{pairs}}}$ with $\nu = n_{\text{pairs}} - 1$.
- **Citation:** Welch (1947); Benjamini & Hochberg (1995).
- **Degenerate Edge Cases:** Row with $n_1 < 2$ or $n_2 < 2$ (or $n_{\text{pairs}} < 2$), or zero pooled/paired variance -> omit SE/CI/*t*/*P* for that row with explicit row-level reason, retain its planned comparison ID, exclude it from the valid-test adjustment set for this procedure and report the skipped count. Apply the A2 family accounting below.

#### SC-A1.5: Correlation Confidence Intervals in Pairwise & Matrix Results (`SP1.1`, `SPD7`)
- **Requirement:** Pairwise correlation and correlation-matrix result sheets MUST report `(1 − α)` confidence intervals for both **Pearson $r$** and **Spearman $\rho$** (already computed internally for Pearson; must no longer be dropped before tab emission).
- **Definition & Formulas:**
  - *Pearson $r$ ($n \ge 4$, $|r| < 1$):* Fisher (1921) $z$-transform $z = \operatorname{atanh}(r)$, $\text{SE}_z = (n - 3)^{-1/2}$, $\text{CI}(r) = \tanh\!\big(z \pm z_{\alpha/2}\,\text{SE}_z\big)$.
  - *Spearman $\rho$ ($n \ge 4$, $|\rho| < 1$):* Bonett & Wright (2000) variance-stabilized Fisher-$z$ interval $z_\rho = \operatorname{atanh}(\rho)$, $\text{SE}_{z_\rho} = \sqrt{\frac{1 + \rho^2/2}{n - 3}}$, $\text{CI}(\rho) = \tanh\!\big(z_\rho \pm z_{\alpha/2}\,\text{SE}_{z_\rho}\big)$.
  - Correlation matrices MUST label intervals as `marginal` (`SP8.6`) even when matrix *P*-values receive Benjamini–Hochberg FDR adjustment.
- **Citation:** Fisher (1921) *Metron* 1:3–32; Bonett & Wright (2000) *Psychometrika* 65:23–28 (`10.1007/BF02294183`).
- **Degenerate Edge Cases:** $n \le 3$ -> omit CI with `"Undefined (n < 4)"`; $|r| = 1$ or $|\rho| = 1$ -> report exact `r = ±1` and omit Fisher-*z* CI with `"Undefined at |r| = 1 (perfect collinearity)"`; ties in Spearman -> midranks applied before computing $\rho$ and noted in methods report.

#### SC-A1.6: Naming Constant (Zero-Variance) Variables in Correlation (`SP10.3`, `SP5.2`, `U7`)
- **Requirement:** Whenever a correlation pair is undefined because one or both variables have zero variance (all finite observed values identical across complete pairs), the result sheet and summary note MUST explicitly name the constant variable(s) separately from pairs omitted for insufficient complete observations ($n < 3$).
- **Citation:** Pearson (1896); Gelman & Hennig (2017).
- **Degenerate Edge Cases:** Both variables constant -> name both; constant only after pairwise complete-case deletion -> state `"Constant across complete pairs"`; single non-missing value -> classify under insufficient complete pairs ($n < 3$), not constant variance.

#### SC-A1.7: Explicit Explanation for Undefined Contingency Effect-Size CIs (`SP1.1`, `SP10.3`)
- **Requirement:** When a 2×2 or $R \times C$ contingency effect-size interval (Odds Ratio via Baptista–Pike, Relative Risk via Koopman, Risk Difference / NNT via Newcombe–Altman, $\phi$, or Cramér's *V*) cannot be computed or is unbounded due to perfect separation, zero cells, or zero row/column margins, CurveBook MUST NOT leave the CI cell silently blank. It MUST display an explicit symbolic/textual explanation (e.g., `"Undefined: zero column margin"`, `"Upper bound ∞ (zero cell in reference group)"`, `"Undefined: perfect separation"`).
- **Citation:** Baptista & Pike (1977); Koopman (1984); Newcombe (1998); Altman (1998).
- **Degenerate Edge Cases:** All-zero table ($N = 0$), zero row or column marginal sum, single-cell populated table, $2 \times 2$ with one zero cell (finite one-sided score bound + $\infty$ opposite bound), diagonal zero cells (perfect separation).

#### SC-A1.8: Explicit Notes for Undefined Geometric and Harmonic Means (`SP10.3`, `SP5.2`)
- **Requirement:** Column descriptive statistics MUST emit an explicit note (and cell reason) whenever a column's geometric mean / geometric SD factor or harmonic mean is undefined, matching row-statistics transparency.
- **Definition:**
  - *Geometric mean* $\exp\!\left(\frac{1}{n}\sum \ln x_i\right)$ and *geometric SD factor* $\exp(s_{\ln x})$: defined strictly when all analyzed $x_i > 0$. If any $x_i \le 0$, omit and note `"Undefined: column contains zero or negative values"`.
  - *Harmonic mean* $n / \sum (1/x_i)$: defined strictly when all analyzed $x_i > 0$ (positive ratio scale; also undefined if any $x_i = 0$ or $\sum x_i^{-1} = 0$). If any $x_i \le 0$, omit and note `"Undefined: column contains zero or non-positive values"`.
- **Citation:** Zar (2010), *Biostatistical Analysis* (5th ed.); Krzywinski & Altman (2013a).
- **Degenerate Edge Cases:** Exact `0.0`, negative values, `-0.0`, single positive value ($n = 1$: geometric/harmonic mean = $x_1$, geometric SD factor undefined for $n < 2$), extreme magnitude underflow/overflow avoided via log-sum formulation.

#### SC-A1.9: Explicit Warning When AUC Averages Repeated/Tied *X* Values (`SP5.1`, `SP8.1`, `U7`)
- **Requirement:** When standalone Area Under the Curve (`AreaUnderCurveSpec`) encounters duplicate/tied *X* coordinates (either across rows with identical *X* or multi-replicate subcolumns), CurveBook MUST continue averaging *Y* at each distinct sorted *X* (per Bailer 1988 / Yeh & Kwan 1978) AND emit an explicit factual notice naming how many repeated *X* values were averaged and how replicates were handled (independent-replicate vs. per-subject SE).
- **Citation:** Yeh & Kwan (1978) *J. Pharmacokinet. Biopharm.* 6:79–98; Bailer (1988) *J. Pharmacokinet. Biopharm.* 16:303–309.
- **Degenerate Edge Cases:** All *X* identical (0 intervals -> `StatsError::InsufficientSampleSize`), single distinct *X* with replicates, unsorted *X* rows, non-finite *X* or *Y*, replicate count $n_j = 1$ at some timepoints (note that within-timepoint variance is unavailable for Bailer SE).

#### SC-A1.10: Apparent (In-Sample) vs. External-Data ROC AUC Inference in Logistic Regression (`SP1.1`, `SP3.2`, `SP10.3`, `SPD7`)
- **Requirement:** Training-sample ROC evaluation of a fitted logistic regression model produces an optimistic *apparent* AUC, and conventional DeLong (1988) inference does not account for parameter estimation / model fitting on the same outcomes (Chen et al., 2013; `SP3.2`). Multiple logistic regression (`GlmSpec` with Binomial logit family, and aligned with `SimpleLogisticRegression`) MUST separate training-sample evaluation from independent/external evaluation strictly:
  1. **Training-sample (in-sample) evaluation:** Report an explicitly labelled **`Apparent (in-sample) AUC`** accompanied by an explicit optimism warning (e.g., `"Apparent (in-sample) AUC — optimistic on training data; evaluate on independent data for valid inference"`), and **MUST OMIT BOTH inferential confidence intervals AND hypothesis-test *P*-values** until a separately validated internal-validation procedure accounting for model fitting is available (matching `SC-B4.9`'s `SP3.2` optimism guard on data-driven cutpoints).
  2. **Independent / external evaluation data (or pre-specified predictor scores not fit on the same outcomes):** Reserve conventional **DeLong (1988) SE, `(1 − α)` CI, and two-sided `H0: AUC = 0.5` hypothesis-test *P*-value** strictly for independent/external evaluation datasets (or fixed pre-specified risk scores not fit on the same outcomes).
  3. **Internal validation (`Demand-gated`):** Separately validated internal-validation procedures accounting for model fitting (optimism-corrected bootstrap or cross-validated AUC) are classified strictly as **`Demand-gated`** rather than approximated by naive in-sample DeLong inference.
- **Definition & Formula:** Given $n_1$ event ($Y=1$) predicted probabilities $\{p_i\}$ and $n_0$ non-event ($Y=0$) predicted probabilities $\{q_j\}$:
  $$\widehat{\text{AUC}} = \frac{1}{n_1 n_0}\sum_{i=1}^{n_1}\sum_{j=1}^{n_0}\psi(p_i, q_j), \quad \psi(p, q) = \mathbb{1}(p > q) + \tfrac{1}{2}\mathbb{1}(p = q)$$
  DeLong structural components $V_{10}(p_i) = \frac{1}{n_0}\sum_j \psi(p_i, q_j)$ and $V_{01}(q_j) = \frac{1}{n_1}\sum_i \psi(p_i, q_j)$ yield $\widehat{\operatorname{Var}}(\widehat{\text{AUC}}) = \frac{S_{10}}{n_1} + \frac{S_{01}}{n_0}$ where $S_{10}, S_{01}$ are sample variances ($n_1 - 1$, $n_0 - 1$). On **independent/external evaluation data**, report $\text{SE} = \sqrt{\widehat{\operatorname{Var}}(\widehat{\text{AUC}})}$, $z = (\widehat{\text{AUC}} - 0.5)/\text{SE}$, $P = \operatorname{erfc}(|z|/\sqrt{2})$, and CI clamped to $[0, 1]$ (with logit-scale CI option in `crates/stats-categorical/src/roc.rs`). On **training-sample evaluation**, emit the apparent AUC with optimism warning only and omit inferential SE, CI, and `AUC = 0.5` *P*-value.
- **Citation:** Chen et al. (2013), *BMC Medical Research Methodology* 13:98 (`doi:10.1186/1471-2288-13-98`, PMC3733611); DeLong, DeLong & Clarke-Pearson (1988) *Biometrics* 44:837–845 (`10.2307/2531595`).
- **Degenerate Edge Cases:**
  - **Zero-variance constant predicted probabilities** (e.g., intercept-only model or all $\hat{p}_i$ equal): report **`AUC = 0.5`**, mark SE, CI, and (where applicable) *P*-value as **undefined (`None` / omitted)** with a typed `SP10.3` reason (`"Undefined: zero variance in predicted probabilities (constant predictions)"`) — NEVER emit a Wilson fallback or `[0.5, 0.5]` and NEVER divide by zero.
  - $n_1 < 2$ or $n_0 < 2$ -> omit SE/CI/*P* with typed `SP10.3` explanation.
  - Perfect separation ($\widehat{\text{AUC}} = 1.0$ or $0.0$, so $S_{10} = S_{01} = 0$) -> report $\widehat{\text{AUC}}$, omit DeLong SE/CI/*P* and emit explicit `"Perfect separation: nonparametric DeLong variance is zero"` note (`SP10.3`).
  - Tied predicted probabilities handled exactly via the $\frac{1}{2}$ kernel.

---

### Workstream A2 — Sphericity & Multiplicity Defaults (1 Capability + Cross-Cutting Multiplicity Contracts)

*(Kruskal–Wallis `MultiplicityMethod::None` skipping Dunn post-hoc comparisons — formerly `SC-A2.2` — shipped in PR `#763`, `40e0aa218`, `crates/stats-anova/src/sheet/one_way/mod.rs`.)*

#### SC-A2.1: Consistent Greenhouse–Geisser $\hat{\varepsilon}$ and Adjusted df in Two- and Three-Way RM ANOVA (`SP4.4`, `SP8.1`, `SP8.2`)
- **Requirement:** Two-way and three-way repeated-measures ANOVA MUST report Greenhouse–Geisser $\hat{\varepsilon}$ (and Huynh–Feldt $\tilde{\varepsilon}$ when selected) AND the adjusted numerator and denominator degrees of freedom $(\text{df}_{1,\text{adj}},\, \text{df}_{2,\text{adj}})$ directly in the ANOVA table for every within-subject main effect and within-subject interaction — matching one-way RM ANOVA.
- **Definition & Formula:** Let $C$ have $p=\operatorname{rank}(C)$ orthonormal rows spanning the effect’s within-subject contrasts. Build $M=C S C^\top$ from the residual covariance $S$ of the repeated observations after accounting for the between-subject design. For a split plot with independent groups, use the pooled within-group covariance. Between-subject contrasts contribute to the test degrees of freedom but do not increase $p$.
  $$\hat{\varepsilon}_{GG} = \operatorname{clamp}\!\left(\frac{(\operatorname{tr} M)^2}{p\,\operatorname{tr}(M^2)},\, \frac{1}{p},\, 1\right), \qquad \text{df}_{1,\text{adj}} = \hat{\varepsilon}\,\text{df}_1, \qquad \text{df}_{2,\text{adj}} = \hat{\varepsilon}\,\text{df}_2$$
  Use the selected correction for $\hat{\varepsilon}$ (one for uncorrected tests). Apply it to the term’s own unadjusted numerator and denominator df. The repeated main effect and its interaction with group share the same within-subject correction in a group × time split plot. Report the df used for the displayed *P* value.
- **Citation:** Greenhouse & Geisser (1959) *Psychometrika* 24:95–112; Huynh & Feldt (1976); Maxwell, Delaney & Kelley (2017), Ch. 11–12.
- **Checks:** With three independent groups and two repeated times, the interaction has numerator df 2 but $p=1$ and $\hat{\varepsilon}_{GG}=1$. With three groups and four times, $p=3$ for both time and group × time, with numerator df 3 and 6 respectively. Use unequal group means and, for the four-time case, non-spherical residuals. Verify epsilon, both adjusted df and *P* against an independent oracle. Include a fully repeated and a mixed three-factor design.
- **Degenerate Edge Cases:** $\operatorname{tr}(M^2) = 0$ (zero within-subject variation) -> $\hat{\varepsilon} = 1$ with note; $p = 1$ -> $\hat{\varepsilon} = 1.0$ without division ambiguity; Huynh–Feldt $\tilde{\varepsilon} > 1$ -> clamped to $1.0$; missing subject cells -> reject classical RM or route to REML mixed model with explicit message (`SP3.7`).

#### Cross-Cutting Multiplicity & Contingency Parameter Contracts Enforced in Pre-1.0 (`SP8.4`, `SP8.6`, `SPD15`, `SPD17`, `R39.15`)
- **Kaplan–Meier Holm default (`SPD15` — `shipped-verify`):** `crates/doc/src/analysis/survival_defaults.rs:105` (`SurvivalAnalysisSpec::default_km_multiplicity_method`, already wired in `crates/ui-state` and `crates/engine`) **already defaults** new Kaplan–Meier analyses with $\ge 3$ active cohorts to `MultiplicityMethod::HolmBonferroni` (and 1–2 cohorts to `None`), while saved projects keep their stored `multiplicity` (`SP4.3`). Mark the Holm default as **shipped (verify & close the `SPD15` doc note)**, and narrow the remaining implementation work strictly to exposing `BenjaminiYekutieliFdr` in the desktop survival dialog (`R39.15`) and verifying `MultiplicitySpec::default()`.
- **Contingency `expected_proportions` (`R39.11` — `partial`):** `crates/ui-egui/src/interaction/text_fields.rs:76,85` already wires the `analyze.expected_proportions` and `edit.contingency.expected_proportions` text widgets; remaining `R39.11` work is narrowed to verifying expected counts vs. percentages entry, normalization, and validation feedback in the desktop contingency modal.
- **Marginal vs. simultaneous interval labelling & expected false positives (`SPD17`):** Every multi-comparison result tab MUST display:
  1. Family name and stable IDs for all planned comparisons, estimable effects, tests entering the adjustment and comparisons displayed. Report each count separately when they differ. Let $m$ denote the actual testing family for the procedure, including the corresponding valid tests when unadjusted. Retain reasons for unavailable estimates or tests. A display filter never changes $m$, adjusted values or coverage.
  2. Procedure name and error rate controlled (`FWER`, `FDR`, `none (unadjusted)`, or `stepwise range`),
  3. Explicit interval coverage semantics via `MultiplicityMethod::interval_coverage()` (`Simultaneous`, `Marginal`, or `Omitted` for step-down/step-up/FDR methods), never implying that adjusting *P*-values adjusts marginal CIs,
  4. For unadjusted families ($m \ge 2$), the expected number of false positives under the universal null: $E[\text{FP} \mid H_0^{\text{all}}] = m \alpha$.

  Verify ten planned row contrasts, two unestimable and eight tested. Show three by an explicit rule. Keep all ten rows and both omission reasons in results. The figure says “3 of 10 planned comparisons shown (8 estimable)”. Give the rule and eight-test basis in the caption. Change the selection and confirm the same adjusted values. Also test an estimable effect without a valid test.

---

### Workstream A3 — Unified Display Precision & P-Value Formatting (2 Capabilities)

#### SC-A3.1 & SC-A3.2: Application-Wide Significant-Digit, SE-Aware Rounding & *P*-Value Format Preferences (`SP1.5`, `SP1.6`, `SPD1`, `DP2.5`, `U13`, `I6.10`)
- **Requirement:** Extend unified numeric and *P*-value display formatting across **all** statistical, regression, nonlinear, survival, and multivariate result sheets, governed by application-wide defaults in `preferences.json` (`WorkspacePreferences`) with optional per-analysis overrides:
  1. **SE-aware automatic rounding (default, Cole 2015):** When an estimate $\hat{\theta}$ is paired with a finite $\text{SE} > 0$, round $\text{SE}$ to 2 significant digits, determining decimal places $d = \max\!\big(0,\, 1 - \lfloor \log_{10}(\text{SE}) \rfloor\big)$ (using scientific notation if $|\log_{10}(\text{SE})| \ge 4$ or configured cutoff), then round $\hat{\theta}$ and both CI endpoints $[L, U]$ to the same decimal precision $d$. When SE is unavailable (or `FixedSignificantDigits(k)` is selected, $k \in [2, 10]$, default `3`), format to $k$ significant digits.
  2. **Unified *P*-value preference:** Store application-wide default `PValueFormat` (`FourDecimal` default, `Apa`, `Nejm`, or `Custom { decimals: 1..=15, scientific_below: Option<f64> }`) and apply it consistently to all newly created analyses while keeping per-analysis override in the result toolbar/inspector.
  3. **Full-precision storage invariant:** Display formatting MUST NEVER mutate stored `f64` values, raw clipboard numeric copies, CSV/XLSX/JSON exports, or downstream DAG recalculations (`SP1.6`).
- **Citation:** Cole (2015) *Arch. Dis. Child.* 100:608–609 (`10.1136/archdischild-2014-307149`); Wasserstein, Schirm & Lazar (2019).
- **Degenerate Edge Cases:** $\text{SE} = 0$ or non-finite -> fall back to `significant_digits` (default 3); exact `0.0` estimate -> display `0` to $d$ decimals (never `-0.00`); subnormal *P* ($< 10^{-300}$) -> render `< 0.0001` (or scientific bound when `scientific_below` enabled), never `0.0000`; locale decimal separator applied solely at display layer (`crates/i18n`).

---

### Workstream A4 — Linear & Nonlinear Regression Completeness & Honesty (6 Capabilities)

*(Explicit non-fitted status `FitStatus::NotFitted` for `plot_function_only` — formerly `SC-A4.7` — shipped in PR `#763`, `40e0aa218`, `crates/fit-models/src/error.rs:26`, `crates/fit/src/solver/fit.rs`.)*

#### SC-A4.1, SC-A4.2 & SC-A4.3: Ordinary Linear Regression df, Observation Counts, Equation & Y-Intercept CI (`SP1.1`, `SP5.2`, `SP8.1`, `SP8.2`, `SPD7`)
- **Requirement:** Ordinary linear regression (`crates/fit/src/linear.rs`) MUST unconditionally report in its primary result table — regardless of whether an X range filter is active or any points were omitted:
  1. Slope *F*-test numerator and denominator degrees of freedom ($\nu_1 = 1$, $\nu_2 = N - 2$; or $\nu_2 = N - 1$ when constrained through origin/fixed point $(X_0, Y_0)$) alongside $F$ and $P$,
  2. Analyzed observation count $N$, omitted/missing count, and user-excluded count per dataset,
  3. Fitted regression equation text ($\hat{Y} = \hat{\beta}_1 X + \hat{\beta}_0$, formatted with current precision),
  4. **Y-intercept $(1-\alpha)$ confidence interval:**
     $$\text{SE}(\hat{\beta}_0) = s_{y\cdot x}\sqrt{\frac{1}{N} + \frac{\bar{x}^2}{S_{xx}}}, \qquad \text{CI}(\beta_0) = \hat{\beta}_0 \pm t_{\alpha/2,\, N-2}\,\text{SE}(\hat{\beta}_0)$$
     alongside slope SE and CI (omitted with `"Fixed by constraint"` when forced through origin/fixed point).
- **Citation:** Draper & Smith (1998), *Applied Regression Analysis* (3rd ed.), Ch. 1; NIST StRD `Norris` / `Pontius`.
- **Degenerate Edge Cases:** $N = 2$ ($\nu_2 = 0$) -> exact line fit, report $\hat{\beta}_0, \hat{\beta}_1$ and omit SE/CI/*F*/*P* with `"No residual degrees of freedom"`; $S_{xx} = 0$ (all *X* identical) -> `FitError::DegeneratePredictors`; $s_{y\cdot x} = 0$ with $N \ge 3$ -> exact noiseless fit, report $\hat{\beta}_0, \hat{\beta}_1$ and mark inferential SE/CI/*F*/*P* as unavailable with `"Exact fit (zero residual variance): inferential SE, CI, and F-test unavailable"` (`SP10.3`) without `NaN` or claiming zero-width certainty.

#### SC-A4.4: Omit Invalid Confidence/Prediction Bands on Ambiguous, Perfect, Robust & Constraint-Limited Fits (`SP6.3`, `SP10.3`)
- **Requirement:** Nonlinear regression (`crates/fit`) and chart curve overlays (`crates/chart`) MUST suppress confidence bands and prediction bands — with an explicit factual reason in the result sheet and caption — whenever any of the following hold:
  1. `FitMethod::RobustCauchy` (least-squares covariance invalid),
  2. `FitStatus::Ambiguous` or any active parameter flagged `Unstable` (singular / ill-conditioned Jacobian, $\kappa(H) > 10/\sqrt{\varepsilon_{\text{mach}}}$ or $\max_k \text{Dependency}_k > 0.9999$),
  3. No residual degrees of freedom, an exact positive-df fit (`FitStatus::PerfectFit`) or unresolved numerical precision that prevents reliable uncertainty estimation (apply `SC-A4.6`),
  4. Active box-constraint boundary hit (`ParameterNote::HitLowerBound` / `HitUpperBound`) where constrained curvature invalidates symmetric delta-method band covariance.
- **Citation:** Bates & Watts (1988), Ch. 2; Gottschalk & Dunn (2005); Ritz et al. (2015).
- **Degenerate Edge Cases:** Global fit where one dataset is constrained/ambiguous -> suppress bands for affected dataset(s) and state which parameters hit bounds or failed identifiability; best-fit curve itself remains plottable (with dashed/flagged styling if ambiguous).

#### SC-A4.5: Back-Transformed $K_i$ with Asymmetric CI for One-Site Competition Binding (`SP6.1`, `SP1.1`, `U3`)
- **Requirement:** `one_site_fit_ki` (`crates/fit-models/src/library/pharma/`) MUST emit derived `Ki` $= 10^{\widehat{\log K_i}}$ with exact monotonic back-transformed asymmetric CI $[10^{L_{\log K_i}},\, 10^{U_{\log K_i}}]$ (matching `two_sites_fit_ki`), keeping optimization on the $\log_{10} K_i$ scale (`SP6.1`).
- **Citation:** Cheng & Prusoff (1973) *Biochem. Pharmacol.* 22:3099–3108; Christopoulos (1998).
- **Degenerate Edge Cases:** Open profile-likelihood endpoint -> propagate `CiBound::Open` cleanly to `Ki` bound; $\log K_i < -300$ or $> 300$ -> guard IEEE-754 underflow/overflow without `Inf`/`0` silent corruption; invalid `HotNM <= 0` or `HotKdNM <= 0` -> typed `FitError::InvalidConstant`.

#### SC-A4.6: Perfect Nonlinear Fit Detection & Safe Omission (`SP6.3`, `SP10.3`)
- **Requirement:** Classify the fit before deriving uncertainty. Preserve failure, non-identifiability, robust-method and active-bound diagnostics. A small residual sum alone cannot establish exact agreement.
  - **Underdetermined.** Fewer active observations than free parameters gives `FitStatus::InsufficientData`. Check rank independently even when there are enough observations.
  - **Saturated.** For an identifiable fit with zero residual df, explain that residual variance cannot be estimated. Keep identifiable estimates. Zero df alone never implies `PerfectFit`.
  - **Exact.** Reserve `FitStatus::PerfectFit` for a verified exact fit with positive residual df. Retain the estimates and explain the zero residual variance.
  - **Near-exact.** Retain supported inference for genuine small nonzero residuals. If numerical resolution prevents a reliable decision, identify that limitation and withhold only unsupported quantities. Never turn rounding or underflow into evidence of certainty.
- **Outputs:** For saturation or an exact fit, mark residual-based SEs, CIs, covariance and correlation matrices, confidence and prediction bands, Extra-SS *F*/*P* and AICc unavailable with the specific reason (`SP10.3`). Carry the reason through results, graphs, captions and machine-readable output. R39.30 validates the numerical decision against an independent oracle before R39.18 commits to its persisted representation.
- **Citation:** Seber & Wild (1989), *Nonlinear Regression*, Ch. 2; Motulsky & Christopoulos (2004).
- **Regression cases:** Fit a constant response with unit weights to $[1,2,3]$ and again after multiplying the responses by $10^{-9}$. The SSEs are $2$ and $2\times10^{-18}$ with two residual df. Both retain nonzero residual variation and the same inference eligibility. Check consistent unit changes on a nonlinear model too, including a near-exact noisy series, a known exact solution and extreme scales. Document tolerances and rounding limits. Reject thresholds with a fixed floor in response units.

---

### Workstream A5 — Unified Diagnostics-Only Residuals & Assumption Data Contracts (5 Capabilities)

> **Ownership boundary with `03` (`FIG-A5`):** This specification (`01`, `SC-A5.1`–`SC-A5.5`) owns **computing and emitting model-appropriate residual tables, assumption diagnostics, Blom Q–Q quantiles, reference-line statistical semantics, and `ResultSheet` diagnostic data bindings** in `crates/stats*`, `crates/fit`, and `crates/doc`. [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`FIG-A5`) owns **rendering, visual styling, and desktop Graph Chooser / Diagnostics menu gallery exposure** of the diagnostic plot presets — zero duplicate ownership. *(Cox scaled Schoenfeld residuals — formerly `SC-A5.6` — moved to `After 1.0` as [`SC-B6.7`](#sc-b67-cox-scaled-schoenfeld-residuals-table--time-transform-values-sp17-sp81-spa25) so it aligns cleanly with `03`'s `After 1.0` `FIG-B15`.)*

#### SC-A5.1: Model-Appropriate Residual Definitions & Shapiro–Wilk Calibration Caveats Across *t*-Tests, ANOVA, RM/REML & GLMs (`SP3.3`, `SP7.3`, `SP8.3`)
- **Requirement:** Residual diagnostics across two-group *t*-tests, one-way / factorial / RM / nested / REML mixed ANOVA, ANCOVA, and GLMs MUST compute **model-appropriate residuals** rather than naive unstandardized per-group tests or raw response residuals:
  - *Equal-variance Student *t*, ordinary one-way/factorial ANOVA & ANCOVA:* pooled within-group / cell-mean / fitted residuals $e_i = y_i - \hat{y}_i$ (on $\ln y_i$ for lognormal variants).
  - *Welch unequal-variance *t*-test & Welch ANOVA:* within-group / group-standardized residuals $e_{gj}^* = (y_{gj} - \bar{y}_g) / s_g$ (preserving group-specific scale rather than pooling heteroscedastic raw residuals as i.i.d.).
  - *Paired *t* / ratio paired *t*:* within-pair centered differences $e_i = d_i - \bar{d}$ (on within-pair log differences for ratio paired).
  - *Repeated-measures ANOVA & REML mixed-effects models:* subject-centered / **conditional residuals** $e_{ij} = y_{ij} - \hat{y}_{ij,\text{cond}}$ (distinguished explicitly from marginal residuals $y_{ij} - X_{ij}\hat{\beta}$, which retain within-subject correlation).
  - *Generalized linear models (logistic, Poisson, NB2):* **deviance and Pearson residuals** (never applying Gaussian Shapiro–Wilk normality tests to binary or count response residuals).
  - **Shapiro–Wilk calibration caveats & `ChecklistStatus::Info`:** For Gaussian-error models, compute diagnostics-only Shapiro–Wilk $W$ (Royston 1992, 1995) on the model-appropriate residuals with `ChecklistStatus::Info` ONLY (never `Pass`, never `Warn`, never prescribing a switch, exclusion, or transformation; `SP3.3`, `SP7.3`). Both the **details drawer and methods report MUST explicitly document**: (a) that non-rejection does not confirm normality (small-*n* low power / large-*n* hypersensitivity), and (b) the **calibration limitations of ordinary Shapiro–Wilk normality tests when applied to dependent (repeated-measures / REML mixed-model) or heteroscedastic (Welch) residuals**, where residual dependence or variance estimation distorts the null distribution of $W$ so $W$ serves strictly as an informal diagnostic alongside Q–Q inspection.
- **Citation:** Royston (1992) *Stat. Comput.* 2:117–119; Royston (1995) *Appl. Stat.* 44:547–551; Rochon, Gondan & Kieser (2012); Kozak & Piepho (2018) *J. Agron. Crop Sci.* 204:86–98; Pinheiro & Bates (2000).
- **Degenerate Edge Cases:** $N_{\text{res}} < 3$ -> omit with `"Requires at least 3 residuals"`; $N_{\text{res}} > 5000$ -> note Royston range limit and emit Q–Q plot / D'Agostino–Pearson diagnostic instead; all residuals identically zero ($W$ undefined) or Welch group $s_g = 0$ -> `"Zero residual variance: standardized residual / normality test not applicable"`; summary-only `(Mean, SD, n)` input -> `"Raw observations unavailable (summary-only input)"`.

#### SC-A5.2 & SC-A5.3: Structured Residual Tables & Residual Normal Q–Q Reference-Line Contract Across Regression & ANOVA (`VP4.4`, `F5.4`)
- **Requirement:**
  - **Structured `Residuals` result tab (`SC-A5.2`, computed & emitted by `01` in `crates/stats*` / `crates/fit`):** One-way and factorial ANOVA (matching linear/multiple regression, nonlinear regression, and ANCOVA) MUST emit a structured `Residuals` result tab containing model-appropriate residuals (`Observed`, `Predicted`, `Residual`, `AbsResidual`, `RowOrder`, and `ExpectedNormalQuantile` via Blom plotting positions $p_i = (i - 0.375)/(n + 0.25)$, $z_i = \Phi^{-1}(p_i)$).
  - **Residual Normal Q–Q reference-line semantics (`SC-A5.3`):** Define the typed `GraphSpec` reference-line mode contract (`QuartileLine` through $(Q_1, Q_3)$ default for unstandardized residuals vs. `IdentityLine` $y = x$ default for standardized residuals) and caption/legend metadata (`F5.4`); visual rendering and desktop presentation are owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`FIG-A5`).
- **Citation:** Blom (1958); Wilk & Gnanadesikan (1968) *Biometrika* 55:1–17; Hullman & Gelman (2021).
- **Degenerate Edge Cases:** $n < 3$ -> omit Q–Q reference line; tied residuals -> deterministic stable sort with distinct plotting positions; summary-only ANOVA -> omit residual tab with factual explanation.

#### SC-A5.4 & SC-A5.5: Actual-vs-Predicted & Homoscedasticity Diagnostic Data & Binding Contracts (`VP4.4`, `F5.4`)
- **Requirement:** Supply typed `ResultSheet` diagnostic-source bindings and residual/predicted data contracts in `crates/stats*`, `crates/fit`, and `crates/doc` for `ActualVsPredictedPlot` (observed $y$ vs. predicted $\hat{y}$ with identity line $y = x$, `F5.4`) and `HomoscedasticityPlot` ($|\text{residual}|$ vs. predicted $\hat{y}$) across linear regression, multiple regression, nonlinear regression, ANCOVA, and one-way/factorial ANOVA. **Ownership split:** `01` (`SC-A5.4`, `SC-A5.5`) owns computing and emitting the underlying residual/predicted data tables and `ResultSheet` diagnostic bindings; [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`FIG-A5`) owns rendering and desktop Graph Chooser / Result-Sheet `"Plot Diagnostics"` gallery exposure (zero duplicate ownership).
- **Citation:** Anscombe (1973); Cook & Weisberg (1982); Hullman & Gelman (2021).
- **Degenerate Edge Cases:** Constant predicted values (intercept-only model) -> preserve vertical stack at $\hat{y}$ without degenerate axis metadata; zero-variance residuals -> emit flat zero series cleanly without panicking.

---

### Workstream A6 — Survival Accounting, Tabular Uncertainty & Status Transparency (5 Capabilities)

#### SC-A6.1 & SC-A6.2: Kaplan–Meier Per-Time Censored Counts, Greenwood SE & Boundary CI Fix (`SP1.1`, `SP5.2`, `SP8.1`, `SP8.3`, `SP10.3`)
- **Requirement:** Kaplan–Meier survival result tables (`crates/stats-survival/src/survival/`) MUST include at every distinct event or censoring time $t_i$:
  - `Time`, `At Risk` ($n_i$), `Events` ($d_i$), **`Censored`** ($c_i$), `Survival` ($\hat{S}(t_i)$), **`Greenwood SE`**, and `(1 − α)` asymmetrical $\log(-\log \hat{S}(t_i))$ CI (`Lower CI`, `Upper CI`).
  - **`Before 1.0` Release Blocker (`crates/stats-survival/src/survival/km.rs:355`, `partial`):** While `crates/stats-survival/src/survival/sheet/mod.rs:363-395` already masks boundary CIs in the displayed number-at-risk sheet, `km_pointwise_ci` at `km.rs:355` still emits raw `(0.0, 0.0)` when `surv <= 0.0` and `(1.0, 1.0)` when `surv >= 1.0` onto `KaplanMeierStep` (falsely claiming zero-width certainty to downstream API/chart callers) and the sheet omits the `Greenwood SE` column altogether. Whenever $\hat{S}(t) = 0$ (final risk set drops to zero, where Greenwood variance is indeterminate $0 \cdot \infty$) or $\hat{S}(t) = 1$ (no events yet, where Greenwood variance collapses to `0`), `km_pointwise_ci` and `KaplanMeierStep` MUST return **undefined (`None` / omitted) with an explicit `SP10.3` explanation** — matching competing-risks Aalen–Johansen (`crates/stats-survival/src/competing_risks.rs`) and NEVER emitting `[0, 0]` or `[1, 1]`.
  - **Deliberate departure from R `survival::survfit`:** R `survival::survfit` returns `[1, 1]` at $S(t) = 1$ and `NA` only at $S(t) = 0$. CurveBook **deliberately omits pointwise CIs (`None` with an explicit `SP10.3` note) at *both* degenerate zero-variance boundaries $S(t) = 0$ and $S(t) = 1$** (matching Aalen–Johansen and refusing to imply certainty when no events have occurred). Accordingly, the `D1` R `survival::survfit` oracle test is pinned to interior timepoints $0 < S(t) < 1$, paired with dedicated boundary assertions confirming `None` + `SP10.3` note at $S(t) \in \{0, 1\}$.
- **Definition & Formula:**
  $$\hat{S}(t) = \prod_{t_i \le t}\left(1 - \frac{d_i}{n_i}\right), \qquad \text{SE}_{\text{Greenwood}}(\hat{S}(t)) = \hat{S}(t)\sqrt{\sum_{t_i \le t} \frac{d_i}{n_i(n_i - d_i)}}$$
  with $n_{i+1} = n_i - d_i - c_i$ (standard convention: events at $t_i$ precede censorings tied at $t_i$).
- **Citation:** Kaplan & Meier (1958) *JASA* 53:457–481; Greenwood (1926); Pocock, Clayton & Altman (2002); Klein & Moeschberger (2003).
- **Degenerate Edge Cases:**
  - $d_i = n_i$ ($\hat{S}(t) = 0.0$ at final event) or $\hat{S}(t) = 1.0$ (Greenwood variance collapses to `0`) -> report $\hat{S}(t)$ without `0/0` NaN, and report the pointwise CI as **undefined (`None` / omitted)** with an explicit `SP10.3` explanation (`"Pointwise Greenwood/log-log CI unavailable at S(t) = 0 or S(t) = 1 where boundary variance is zero or indeterminate"`), never `[0, 0]` or `[1, 1]`.
  - Censoring-only timepoint ($d_i = 0, c_i > 0$) -> $\hat{S}(t)$ and Greenwood SE remain unchanged while `Censored` and subsequent `At Risk` update.
  - All observations censored ($d = 0$) -> $\hat{S}(t) = 1.0$, pointwise CIs undefined (`None` / omitted with `SP10.3` note), median survival `"Undefined (not reached)"`.

#### SC-A6.3: Survival Table Scale & Orientation Parity (Fraction/Percent × Survival/Event) (`SP1.7`, `DP1`, `DP2.5`)
- **Requirement:** Kaplan–Meier result tables MUST support the same 2×2 display orientation as survival graphs: `Survival` ($\hat{S}(t)$) vs. `Cumulative Event / Death` ($\hat{F}(t) = 1 - \hat{S}(t)$), formatted as `Fraction` ($[0, 1]$) or `Percent` ($[0, 100\%]$).
  - Under cumulative event orientation, $\text{SE}(\hat{F}(t)) = \text{SE}(\hat{S}(t))$ and CI bounds invert monotonically $[1 - U_S,\, 1 - L_S]$ (multiplied by `100` in percent mode). Default remains `Survival` + `Fraction` (or `Percent` matching graph preference), with column headers naming the exact scale.
- **Citation:** Pocock, Clayton & Altman (2002); Klein & Moeschberger (2003).
- **Degenerate Edge Cases:** Changing display scale NEVER alters log-rank tests, hazard ratios, median survival, or underlying `f64` survival probabilities.

#### SC-A6.4: Custom Text & Numeric Event/Censored Status Codes (`SP5.2`, `SP8.1`, `DP2.5`)
- **Requirement:** Both `Survival` and `MultipleVariables` survival/Cox analyses MUST accept arbitrary case-trimmed **text** or **numeric** status codes for `event_code` and `censored_code` (e.g., `"Dead"`/`"Alive"`, `"Event"`/`"Censored"`, `"1"`/`"0"`), while preserving existing numeric defaults (`1` = event, `0` = censored) and `treat_other_as` policy (`Omit` default, `Event`, or `Censored`).
- **Citation:** Broman & Woo (2017) *Am. Stat.* 72:2–10.
- **Degenerate Edge Cases:** Identical event and censored code -> validation error (`StatsError::InvalidParameter`); whitespace padding (`" Dead "`) -> trimmed on match; unrecognized status tokens -> counted explicitly under `Other/unrecognized status rows` per `treat_other_as`.

#### SC-A6.5: Explicit Accounting of Blank Rows & Impossible Negative Times (`SP5.2`, `SP8.1`, `DP4.4`)
- **Requirement:** Survival and Cox analyses MUST NOT abort opaquely when a table contains blank rows or impossible negative times ($t_i < 0$). Instead, CurveBook MUST exclude those rows from estimation, continue analyzing valid rows ($t_i \ge 0$ with valid status), and report separate factual counts in the survival data summary:
  - `Total rows`, `Analyzed rows (events / censored)`, `Blank or missing time/status rows`, `Invalid negative-time rows (t < 0)`, `User-excluded rows`, and `Unrecognized status rows`.
  - If zero valid rows remain after exclusion, return a typed `StatsError::InsufficientSampleSize` naming the exact breakdown.
- **Citation:** Percie du Sert et al. (2020); Pocock, Clayton & Altman (2002).
- **Degenerate Edge Cases:** `t = 0.0` (valid baseline time -> allowed, with note if event occurs at $t = 0$); `t = -0.0` -> normalized to `0.0`; `NaN` or `±Inf` time -> counted under invalid/non-finite rows rather than panicking.

---

### Workstream A7 — Prospective Power Planning & Reproducible Simulation (2 Capabilities)

*(Core `"Power at n = ..."` wording & `POWER_PLANNING_ONLY_NOTE` [`SPD8`] — formerly `SC-A7.1` — already shipped on `main` [§1]; only the minor remaining display cleanup for the `"AchievedPower"` scalar key at `crates/stats-power/src/power/sheet.rs:877` + adding the integer-rounding sentence is tracked under `After 1.0` as [`SC-B7.11`](#sc-b711-clarify-prospective-power-labels-and-integer-rounding-sp111-spd8-sp102), alongside the purely additive 2D Minimum Detectable Effect [MDE] power grid [`SC-B7.10`](#sc-b710-minimum-detectable-effect-mde-table-across-varying-sample-size-and-power-sp111).)*

#### SC-A7.1: Desktop Unequal Allocation Ratio with Single Pooled SD (`SP11.1`, `DP2.5`)
- **Requirement:** Expose the existing `curvebook-stats-power` unequal allocation ratio $r = n_2 / n_1 > 0$ (default `1.0`) alongside the single pooled SD ($\sigma$) input in desktop Power Studio for two-sample *t*-tests (Student and Welch) and two-proportion designs, computing $n_1 = \lceil n_1^* \rceil$, $n_2 = \lceil r \cdot n_1^* \rceil$, total $N = n_1 + n_2$, and matching Type S / Type M design-analysis metrics (`SP11.1`).
- **Citation:** Jan & Shieh (2011) *Br. J. Math. Stat. Psychol.* 64:191–206; Gelman & Carlin (2014).
- **Degenerate Edge Cases:** $r \le 0$ or non-finite -> validation error; extreme ratio ($r < 0.05$ or $r > 20$) -> ensure $n_1 \ge 2$ and $n_2 \ge 2$ so Welch–Satterthwaite and Student df stay $\ge 2$.

#### SC-A7.2: Explicit Reproducible Seeds Across XY, Column & Headless 2×2 Simulations (`SP8.1`, `SP8.7`)
- **Requirement:** All synthetic-data simulation workflows (XY curve simulation, Column distribution simulation, and 2×2 contingency simulation) MUST expose an explicit integer `seed: u64` input (`1..=2^53−1` JS-safe), record the executed seed in the generated table's lineage/Info metadata and methods report, and reproduce identical datasets across reruns on the same platform (`SP8.1`). Desktop XY and Column prospective power/simulation dialogs keep their explicit seed control; per [`04-1x-compatibility-and-extensibility.md` §2.2.5](04-1x-compatibility-and-extensibility.md#225-power-synthetic-data-simulation--monte-carlo-execution) (`DP2.5`, `U13`), **2×2 contingency table simulation MUST remain headless-only** (`curvebook-engine`, `curvebook-cli`, `curvebook-mcp`, with explicit recorded seed per `SP8.7` and zero desktop simulation dialog exposure). Random group allocation (`table.randomizeGroups`) and row sampling (`table.randomSampleRows`) remain unpredictable-by-default unless a seed is explicitly supplied (`SP8.7`).
- **Citation:** Percie du Sert et al. (2020); `SP8.1`, `SP8.7`.
- **Degenerate Edge Cases:** Seed `0` or out-of-JS-safe-range -> normalize/reject with clear range hint; rerun with same seed and same parameters -> bit-identical synthetic values.

---

### Cross-Spec Figure & Annotation Dependencies (Owned by `03-scientific-figure-essentials.md`)

Visual figure defaults, diagnostic plot rendering & gallery exposure, live-linked graph annotations, on-figure omission counters, and `GraphSheet` freezing are canonically owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) and are not double-counted in Pillar 1's totals. Pillar 1 supplies the typed statistical outputs, residual tables, family metadata, and provenance invariants listed below:

| Figure / Annotation Capability | Canonical Owner in Spec `03` | Upstream Statistical & Provenance Contract Supplied by Spec `01` |
|---|---|---|
| Bar baseline integrity & clipped-baseline warning (`VPD4`) | [`FIG-A9`](03-scientific-figure-essentials.md#33-inference-integrity-fit-boundaries--data-loss-warnings) | Scale/ratio semantics and non-positive domain handling (`SC-A1.8`, `SC-A4.*`). |
| Paired differences & estimation plots (`VPD6`) | [`FIG-A3`](03-scientific-figure-essentials.md#31-honest-distribution-nested-paired--multi-comparison-views) | Subject-ID pairing integrity, subtraction direction, and within-pair difference / log-ratio estimates & CIs (`SC-A1.3`). |
| Multiple-comparisons simultaneous CI forest plot (`VP4.9`) | [`FIG-A4`](03-scientific-figure-essentials.md#31-honest-distribution-nested-paired--multi-comparison-views) | Complete contrast families, `IntervalCoverage` (`Simultaneous` / `Marginal` / `Omitted`), and separate planned, estimable and tested IDs with testing family size $m$ (Workstream A2). |
| Unified residual diagnostics plots (`ActualVsPredictedPlot`, `HomoscedasticityPlot`, Residual Normal Q–Q) & desktop gallery exposure (`VP4.4`, `F5.4`) | [`FIG-A5`](03-scientific-figure-essentials.md#31-honest-distribution-nested-paired--multi-comparison-views) | Model-appropriate residual definitions, `Residuals` tab computation, Blom quantiles, Q–Q reference-line contract, and `ResultSheet` diagnostic bindings (`SC-A5.1`–`SC-A5.5`). |
| Nested scatter & Nested SuperPlot visual hierarchy (`VPD8`) | [`FIG-A1`](03-scientific-figure-essentials.md#31-honest-distribution-nested-paired--multi-comparison-views) | Independent experimental-unit count $n_{\text{units}}$ vs. technical-replicate counts and nested group descriptives (`SC-A1.2`). |
| Interpolated point overlay & dashed extrapolation cue (`VPD5`) | [`FIG-A7`](03-scientific-figure-essentials.md#33-inference-integrity-fit-boundaries--data-loss-warnings) | Observed predictor span $[X_{\min}, X_{\max}]$, out-of-range midpoint flags, invalid-band suppression status (`SC-A4.4`, `SC-A4.6`), and shipped `FitStatus::NotFitted`. |
| Counted alerts for missing error bars, off-scale points & omitted rows (`VP8.1`, `F4.3`) | [`FIG-A9`](03-scientific-figure-essentials.md#33-inference-integrity-fit-boundaries--data-loss-warnings) | Exact missing, excluded, and invalid-row accounting in `ResultSheet` summaries (`SC-A1.2`, `SC-A1.3`, `SC-A4.2`, `SC-A6.5`). |
| Live-linked comparison brackets (incl. row *t*-tests & one-sample), CLD/star caption explanations, Remove All & subset picker with planned denominator (`SP7.4`, `SP8.6`, `SPD6`, `SPD19`) | [`FIG-A8`](03-scientific-figure-essentials.md#33-inference-integrity-fit-boundaries--data-loss-warnings) | Live `ResultSheet` contrast `PairKey`s, numeric *P*/*q* formatting (`SC-A3.1`–`A3.2`), multiplicity metadata, and `curvebook-methods-report` provenance (Workstream A2, `SC-A1.4`). |
| Cox `SchoenfeldResidualsPlot` rendering & desktop gallery exposure (`SP1.7`, `SPA25`, `VP4.4`) | [`FIG-B15`](03-scientific-figure-essentials.md#43-multivariate-clustering-roc-study-planning--survival-figures-5) *(After 1.0 / `1.x`)* | Cox `Scaled Schoenfeld Residuals` result tab, time-transform values ($t_k$, $1 - \hat{S}(t_k)$, rank), and Grambsch–Therneau test values (`SC-B6.7`, `After 1.0`). |
| `GraphSheet` freezing against upstream edits (`VP8.2`) | [`FIG-B32`](03-scientific-figure-essentials.md#46-palettes-multi-panel-layouts-graph-freezing-clipboard--monochrome-office-export-6) *(After 1.0 / `1.x`)* | Upstream `DataSheet`/`ResultSheet` revision lineage and provenance snapshot metadata (`SP8.1`). |

---

## 4. After 1.0 (`1.x`) Committed Enhancements (67 Capabilities)

After 1.0 (`1.x`) capabilities build directly on the Before 1.0 (`Pre-1.0`) data model and adhere to identical `D1`, `SP4.3`, and `DP2.5` standards.

### Workstream B1 — Integrated Manual-Exclusion Sensitivity (`SP5.4`) & Transform Uncertainty Policy (2 Capabilities)

#### SC-B1.1: Unified `SP5.4` Manual-Exclusion Sensitivity Comparison (All-Data vs. Manually Excluded) (`SP5.1`, `SP5.4`, `SP3.2`, `SP7.2`, `R26.12`)
- **Delivery** · [R26.12](../ROADMAP.md#r2612-exclusion-sensitivity-comparison-manual-exclusions)
- **Requirement:** Replace fragmented `"cleaned copy"` habits with a unified, non-destructive **Manual-Exclusion Sensitivity Comparison** backed by the shared read-only, non-persisted (`#[serde(skip)]`, zero `.curvebook` schema change) `SensitivityComparisonReport` framework defined in [`04-1x-compatibility-and-extensibility.md` §4.4.2](04-1x-compatibility-and-extensibility.md#442-unified-analysis-sensitivity-comparison-framework-sp54) and [`docs/ROADMAP.md` `R26.12`](../ROADMAP.md#r2612-exclusion-sensitivity-comparison-manual-exclusions):
  - **Committed `After 1.0` (`1.x`) scope — manual exclusions only:** Whenever manually excluded cells fall inside an analysis's direct source `DataSheet` scope (across column tests, one-way/factorial ANOVA, linear regression, and nonlinear curve fitting), re-evaluate the identical `AnalysisSpec` with in-scope manual exclusions temporarily restored while holding the model, weighting, and target estimand fixed (`SP5.4`, `SP3.2`). Raw source data ALWAYS remain intact (`SP5.1`).
  - **Parked scope boundary (`SPD4`):** Automatic ROUT `OutlierHandling::Eliminate` all-points fit comparison (`SPD4`) remains **separately parked** in [`docs/ROADMAP.md`](../ROADMAP.md#parked) and is **not** part of this committed `After 1.0` (`1.x`) deliverable. When a nonlinear fit has active ROUT elimination alongside manual exclusions, this comparison restores manual exclusions only and MUST label the arm accurately as `"Manual exclusions restored (ROUT elimination still active)"`.
  - **Reporting & non-blocking execution:** Present a side-by-side comparison reporting **All Data (manual exclusions restored)** vs. **Current (manually excluded)** headline estimates, CIs (`SP1.6` precision), and *n* computed asynchronously on a cancellable background worker (`I8.2`) cached by `(result_sheet_id, mutation_seq)` so the draw thread never blocks. Emit one factual sentence in `methods-report` (`PlainText`, `Markdown`, `LaTeX`) reporting both estimates and CIs, noting that data-dependent exclusions remain post-selection (`SP3.2`) and never judging results `"unchanged"` (`SP7.2`).
  - **Eligibility:** Explicitly reject `FrozenStale`, `Imported`, `ImportedStale`, `Failed`, and chained-analysis sources with humanized diagnostic text rather than fabricating comparisons.
- **Citation:** Aguinis, Gottfredson & Joo (2013); Steegen et al. (2016); `SP5.4`, `SP3.2`, `SP7.2`.
- **Degenerate Edge Cases:** Zero in-scope manually excluded cells -> omit sensitivity comparison (zero clutter); restoring or keeping exclusions leaves insufficient *n* for refit -> display available arm intact with humanized failure explanation (`I7.1`); active ROUT fit -> keep ROUT active in both arms and label explicitly per above.

#### SC-B1.2: Transform SD/SEM Omit Policy on Desktop (`SP1.2`, `SP10.3`)
- **Delivery** · [R40.1](../ROADMAP.md#r401-propagate-uncertainty-through-transforms)
- **Requirement:** Expose the existing engine `Omit` error-propagation policy alongside `Endpoint` (transforming $\bar{y} \pm s$) and `Delta` (first-order Taylor $|g'(\bar{y})|\, s$) in the desktop Transform modal whenever pre-summarized `(Mean, SD/SEM, n)` columns undergo a nonlinear transformation (e.g., $\log_{10}$, $1/Y$, logit) where linear SD/SEM propagation is invalid or undefined.
- **Citation:** Carroll & Ruppert (1988); Krzywinski & Altman (2013a).
- **Degenerate Edge Cases:** Endpoint $\bar{y} - s \le 0$ under $\log$ transform -> omit lower endpoint with explicit domain note; $g'(\bar{y})$ undefined/infinite -> omit delta SE with explanation.

---

### Workstream B2 — Two-Group, Exact Nonparametrics, Contingency & Descriptive Enhancements (14 Capabilities)

#### SC-B2.1 & SC-B2.2: Exact Small-Sample Wilcoxon Signed-Rank (with Ties) & Exact Friedman *P*-Values (`SP8.2`, `D1`)
- **Delivery** · [R40.2](../ROADMAP.md#r402-validate-exact-small-sample-tests)
- **Requirement:**
  - **Wilcoxon signed-rank (`SC-B2.1`):** Compute exact permutation *P*-values even in the presence of tied non-zero differences or Pratt (1959) zero differences via exact dynamic programming over doubled integer ranks $2 R_i \in \mathbb{Z}^+$ (Streitberg & Röhmel 1986 shift algorithm) up to a bounded state-space budget ($n \le 50$ or DP states $\le 5 \times 10^5$), falling back to tie-adjusted continuity-corrected normal approximation beyond the budget.
  - **Friedman test (`SC-B2.2`):** Compute exact small-sample Friedman *P*-values via exact block rank-sum convolution for small $(k, b)$ within bounded DP budget (e.g., $k = 3, b \le 15$; $k = 4, b \le 8$; $k = 5, b \le 5$), falling back to $\chi^2_{k-1}$ asymptotic approximation beyond the budget.
  - Both MUST state `"Exact"` vs. `"Asymptotic normal / chi-square approximation"` in the result table and methods report (`SP8.2`).
- **Citation:** Streitberg & Röhmel (1986) *Stat. Software Newsl.* 12:10–17; Pratt (1959) *JASA* 54:655–667; Friedman (1937) *JASA* 32:675–701; Odeh (1977) *Commun. Stat. Simul. Comput.* 6:29–48.
- **Degenerate Edge Cases:** All differences zero -> $P = 1.0$ (`Exact`); all tied within every Friedman block -> $Q = 0$, $P = 1.0$; $n$ where minimum attainable $P > \alpha$ -> trigger `SP7.5` unreachable-significance note.

#### SC-B2.3: Geometric SD Factor on Ratio Paired *t*-Tests (`SP1.2`, `SP1.3`, `SP3.1`)
- **Delivery** · [R40.3](../ROADMAP.md#r403-complete-paired-and-one-sample-summaries)
- **Requirement:** Ratio paired *t*-tests MUST report the **Geometric SD factor** ($\text{GSD} = \exp(s_{\ln(y_B/y_A)})$, multiplicative data spread $\ge 1$, matching one-sample ratio *t*-test) alongside the back-transformed geometric mean of ratios and its asymmetric `(1 − α)` CI. Do NOT invent a `"geometric SE"` metric; precision is conveyed faithfully by the asymmetric back-transformed CI (`SP1.2`, `SP1.3`).
- **Citation:** Kirkwood (1979) *Biometrics* 35:908–909; Lew (2007).
- **Degenerate Edge Cases:** Any non-positive value in a pair -> typed `StatsError::NonPositiveValue` naming offending row; identical ratios ($s_{\ln r} = 0$) -> $\text{GSD} = 1.0$.

#### SC-B2.4 & SC-B2.5: One-Sample Median Discrepancy & Paired Signed-Rank *W* Statistic (`SP1.1`, `SP8.1`, `SP8.2`, `SP8.3`)
- **Delivery** · [R40.3](../ROADMAP.md#r403-complete-paired-and-one-sample-summaries)
- **Requirement:**
  - **One-sample Wilcoxon (`SC-B2.4`):** Report the descriptive sample **Median discrepancy** ($\operatorname{median}(x_i) - \mu_0$) clearly labelled separately from the **Hodges–Lehmann pseudomedian discrepancy** $\operatorname{median}_{i \le j}\frac{(x_i - \mu_0) + (x_j - \mu_0)}{2}$, its `(1 − α)` interval, exact achieved coverage level, and symmetry assumption (`SP8.3`, `VP1.3`).
  - **Paired Wilcoxon (`SC-B2.5`):** Report the combined signed-rank statistic **$W = W_+ - W_-$** alongside $W_+$ (sum of positive ranks) and $W_-$ (sum of negative ranks) with its exact mathematical definition in the footnote/methods report so readers can reconcile against both $W = W_+ - W_-$ and $T = \min(W_+, W_-)$ conventions.
- **Citation:** Wilcoxon (1945) *Biom. Bull.* 1:80–83; Hodges & Lehmann (1963) *Ann. Math. Stat.* 34:598–611; Pratt (1959).
- **Degenerate Edge Cases:** $n < 3$ -> report sample median discrepancy, omit CI with `"Insufficient n"`; all $x_i = \mu_0$ -> $W = W_+ = W_- = 0$, $P = 1.0$.

#### SC-B2.6 & SC-B2.7: 2×2 Diagnostic Likelihood Ratios ($\text{LR}_+$, $\text{LR}_-$) and Desktop $\phi$ / Cramér's *V* with CIs (`SP1.1`, `SP1.3`, `U2`)
- **Delivery** · [R40.4](../ROADMAP.md#r404-complete-diagnostic-tables)
- **Requirement:**
  - **Diagnostic likelihood ratios (`SC-B2.6`):** Report positive and negative likelihood ratios in 2×2 diagnostic contingency results alongside PPV/NPV:
    $$\text{LR}_+ = \frac{\text{Sens}}{1 - \text{Spec}} = \frac{a/(a+c)}{b/(b+d)}, \qquad \text{LR}_- = \frac{1 - \text{Sens}}{\text{Spec}} = \frac{c/(a+c)}{d/(b+d)}$$
    with **Koopman (1984)** score confidence intervals (exact constrained-MLE ratio of two independent binomial proportions — handles zero cells cleanly without ad-hoc continuity hacks; Simel, Samsa & Matchar 1991 log-scale asymptotic CI retained only as documented reference).
  - **Phi & Cramér's *V* (`SC-B2.7`):** Expose the existing engine's $\phi$ ($2 \times 2$) and Cramér's $V = \sqrt{\chi^2 / [N \min(R-1, C-1)]}$ with noncentral-$\chi^2$ CIs in the desktop Contingency dialog under Effect Sizes (`DP2.4`), obeying `SC-A1.7` on zero margins / perfect separation.
- **Citation:** Koopman (1984) *Biometrics* 40:513–517; Simel, Samsa & Matchar (1991) *J. Clin. Epidemiol.* 44:763–770; Smithson (2003).
- **Degenerate Edge Cases:** $\text{Spec} = 1$ ($b = 0$) -> $\text{LR}_+ = \infty$ with finite lower Koopman bound and upper bound $\infty$; $\text{Sens} = 1$ ($c = 0$) -> $\text{LR}_- = 0$ with lower bound `0` and finite upper Koopman bound; $a+c = 0$ or $b+d = 0$ -> undefined with explicit explanation.

#### SC-B2.8: Per-Pair Exact vs. Approximate Indicator in Spearman Matrices (`SP8.2`)
- **Delivery** · [R40.5](../ROADMAP.md#r405-select-correlation-pairs-and-data-policy)
- **Requirement:** When a Spearman correlation matrix mixes exact small-sample *P*-values and asymptotic approximations (due to varying pairwise complete $n_{ij}$ or ties), mark each pair inline (e.g., footnote marker `a` / `e` or compact status token without spawning an extra tab) and define the markers in the table footnote and methods report.
- **Citation:** Best & Roberts (1975, AS 89) *Appl. Stat.* 24:377–379.
- **Degenerate Edge Cases:** Uniformly exact or uniformly approximate matrix -> omit per-cell markers and state the single reference distribution in the header/methods report (`SP10.1`).

#### SC-B2.9, SC-B2.10 & SC-B2.11: AUC Below-Baseline Peaks, Qualifying Peak Area & Replicate CI (`SP1.1`, `SP5.1`, `SP8.1`, `DP2.5`)
- **Delivery** · [R40.6](../ROADMAP.md#r406-report-peak-areas-and-replicate-handling)
- **Requirement:**
  - **Below-baseline peaks (`SC-B2.9`):** Add explicit `include_below_baseline_peaks: bool` (default `false`, matching existing behavior) controlling whether negative excursions below `baseline` are detected and tabulated alongside positive peaks, reporting positive area, negative area, and signed net area transparently.
  - **Total vs. qualifying peak area (`SC-B2.10`):** Report `Total area` (above + below baseline), `Total qualifying peak area` (sum of areas of peaks passing user minimum-height/width filters), and `Net area` (positive minus negative) together.
  - **Independent-replicate AUC CI (`SC-B2.11`):** Pair Bailer (1988) independent-replicate $\text{SE}(\widehat{\text{AUC}}) = \sqrt{\sum_j c_j^2 s_j^2 / n_j}$ with a validated $(1-\alpha)$ CI using **Nedelman, Gibiansky & Lau (1995)** Satterthwaite effective degrees of freedom:
    $$\nu_{\text{eff}} = \frac{\left(\sum_j c_j^2 s_j^2 / n_j\right)^2}{\sum_j \frac{(c_j^2 s_j^2 / n_j)^2}{n_j - 1}}, \qquad \text{CI} = \widehat{\text{AUC}} \pm t_{\alpha/2,\, \nu_{\text{eff}}}\,\text{SE}(\widehat{\text{AUC}})$$
- **Citation:** Bailer (1988); Nedelman, Gibiansky & Lau (1995) *Pharm. Res.* 12:124–128 (`10.1023/A:1016255124336`).
- **Degenerate Edge Cases:** Any timepoint with $n_j < 2$ -> variance term undefined for that point, omit CI with explicit note; all $s_j = 0$ -> `SE = 0`, omit *t*-CI with `"Zero replicate variance"`; no qualifying peaks -> `Total qualifying peak area = 0.0`.

#### SC-B2.12 & SC-B2.13: Unified Custom Confidence Level for Descriptive & Row Statistics (`SP1.1`, `DP1`, `DP2.5`)
- **Delivery** · [R40.7](../ROADMAP.md#r407-extend-descriptive-confidence-levels)
- **Requirement:** R39.6 (`EW-A14`) already covers decimal entry and propagation for every existing configurable interval, including column and row statistics. R40.7 owns only additional interval capabilities in Column Descriptive Statistics (`SC-B2.12`) and Row Statistics (`SC-B2.13`). Audit mean, geometric, harmonic, RMS and exact binomial median intervals per route. Extend only missing supported cases and record evidence for those already available. Reuse the same control and validation. Report achieved coverage for discrete median intervals alongside the requested level.
- **Citation:** `crates/math/src/pvalue.rs`; Hyndman & Fan (1996).
- **Degenerate Edge Cases:** Out-of-range input (`< 0.01`, `> 99.99`, `<= 0`, `>= 100`, `NaN`, `±Inf`) -> inline validation error and blocked submission with zero silent clamping (matching `EW-A14`); exact median CI when $n$ cannot achieve requested level (e.g., 99% at $n = 5$) -> report widest attainable order-statistic interval $[x_{(1)}, x_{(n)}]$ with its exact actual coverage (e.g., `93.75%`) and explicit note.

#### SC-B2.14: Exact Unbinned Empirical Cumulative Distribution Function (`SP2.1`)
- **Delivery** · [R40.8](../ROADMAP.md#r408-return-the-exact-empirical-distribution)
- **Requirement:** Add an unbinned `ExactECDF` mode to `FrequencyDistribution` (`crates/stats-categorical/src/frequency.rs`) emitting each distinct sorted observation $x_{(k)}$, multiplicity $c_k$, cumulative count $C_k = \sum_{j \le k} c_j$, exact empirical CDF $\hat{F}_n(x_{(k)}) = C_k / n$, and optional Dvoretzky–Kiefer–Wolfowitz (DKW, Massart 1990) simultaneous $(1-\alpha)$ confidence band $\hat{F}_n(x) \pm \sqrt{\frac{\ln(2/\alpha)}{2n}}$ clamped to $[0, 1]$.
- **Citation:** Dvoretzky, Kiefer & Wolfowitz (1956); Massart (1990) *Ann. Probab.* 18:1269–1283.
- **Degenerate Edge Cases:** Empty column -> `StatsError::InsufficientSampleSize`; all ties -> single step from `0` to `1` at $x_{(1)}$.

---

### Workstream B3 — ANOVA, Mixed-Effects Models & Post-Hoc Multiplicity Enhancements (8 Capabilities)

#### SC-B3.1: Consistent Subscripted Effect Sizes Across All ANOVA & Mixed Variants (`SP1.3`, `SPD7`)
- **Delivery** · [R40.9](../ROADMAP.md#r409-report-effects-and-mixed-model-predictions)
- **Requirement:** Report one clearly subscripted standardized effect size per effect across RM one-way, Welch one-way, nested, and REML mixed-effects ANOVA (closing parity with ordinary one-way and factorial ANOVA):
  - RM one-way & factorial RM: generalized eta-squared $\eta^2_G$ (Olejnik & Algina 2003; Bakeman 2005) and partial $\eta^2_p = \text{SS}_{\text{eff}} / (\text{SS}_{\text{eff}} + \text{SS}_{\text{err,eff}})$.
  - Welch one-way ANOVA: adjusted $\omega^2_{\text{Welch}}$ (or clearly subscripted $\eta^2_p$ computed from Welch $F$, $\nu_1$, $\nu_2$: $\frac{\nu_1 F}{\nu_1 F + \nu_2}$ with exact subscript and definition).
  - Nested & REML mixed models: Kenward–Roger partial $\eta^2_p = \frac{\nu_1 F}{\nu_1 F + \nu_2}$ per fixed effect alongside Nakagawa & Schielzeth (2013) marginal $R^2_m$ and conditional $R^2_c$ for the overall mixed model.
  - Never emit `"small"`/`"medium"`/`"large"` labels (`SP1.3`).
- **Citation:** Olejnik & Algina (2003) *Psychol. Methods* 8:434–447; Bakeman (2005) *Behav. Res. Methods* 37:379–384; Lakens (2013); Nakagawa & Schielzeth (2013) *Methods Ecol. Evol.* 4:133–142.
- **Degenerate Edge Cases:** $\nu_2 \le 0$ or $F$ undefined -> omit effect size with note; singular REML variance component ($\hat{\sigma}_u^2 = 0$) -> $R^2_c = R^2_m$ with singular-fit flag (`SP3.7`).

#### SC-B3.2 & SC-B3.3: REML Mixed-Model Predicted Marginal Means & Random-Effect SDs (`SP1.1`, `SP1.2`, `SP1.3`, `SP3.7`, `SP5.2`)
- **Delivery** · [R40.9](../ROADMAP.md#r409-report-effects-and-mixed-model-predictions)
- **Requirement:**
  - **Predicted marginal means (`SC-B3.2`):** REML mixed-effects analyses (including repeated measures with missing values) MUST emit an `Estimated Marginal Means` tab listing each cell/level's REML-predicted mean $\hat{\mu}_k = L_k \hat{\beta}$, SE $\sqrt{L_k \widehat{\operatorname{Cov}}_{\text{KR}}(\hat{\beta}) L_k^\top}$, Kenward–Roger/Satterthwaite df, and `(1 − α)` CI alongside raw observed *n* and missing count.
  - **Random-effect & residual SD (`SC-B3.3`):** Single random-intercept REML variance-component tables MUST report both variance ($\hat{\sigma}_u^2, \hat{\sigma}_e^2$) and data-unit standard deviation ($\hat{\sigma}_u, \hat{\sigma}_e$) — matching multi-random-term and nested models.
- **Citation:** Kenward & Roger (1997) *Biometrics* 53:983–997; McNeish & Stapleton (2016).
- **Degenerate Edge Cases:** Zero-boundary $\hat{\sigma}_u^2 = 0$ -> report `SD = 0.0`, flag singular fit (`SP3.7`); negative variance under explicit `RemlZeroVariancePolicy::Unbounded` -> omit SD with `"Undefined (negative unbounded variance estimate)"`.

#### SC-B3.4 & SC-B3.5: Factorial Cell/Row/Column/Grand Means & Unbalanced Least-Squares Marginal Means (`SP1.1`, `SP1.2`, `SP5.2`, `SP8.1`)
- **Delivery** · [R40.10](../ROADMAP.md#r4010-handle-factorial-summaries)
- **Requirement:**
  - **Factorial means table (`SC-B3.4`):** Two-way (and three-way) ANOVA MUST emit a `Cell & Marginal Means` tab containing every cell mean (with SD and *n*), row marginal means, column marginal means, and the grand mean — serving as the canonical `After 1.0` (`1.x`) requirement for both raw-replicate tables and pre-summarized `(Mean, SD, n)` summary-data two-way ANOVA tables (cross-linked from [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md)), where sufficient statistics $(n_{ij}, \bar{y}_{ij}, s_{ij})$ yield exact cell/marginal means, pooled $\text{SS}_{\text{err}} = \sum (n_{ij} - 1) s_{ij}^2$, and Type I/III ANOVA without requiring raw points while marking raw-only diagnostics as unavailable.
  - **Unbalanced EMMs (`SC-B3.5`):** Whenever cell sample sizes are unequal (unbalanced factorial ANOVA), tabulate **Least-Squares Estimated Marginal Means (EMMs)** with SEs and `(1 − α)` CIs in columns explicitly labelled apart from **Raw (observed) Means** (`"Raw Mean (weighted by n)"` vs. `"Least-Squares Marginal Mean (equal cell weights)"`).
- **Citation:** Searle, Speed & Milliken (1980) *Am. Stat.* 34:216–221; Maxwell, Delaney & Kelley (2017).
- **Degenerate Edge Cases:** Missing cell ($n_{ij} = 0$) in unbalanced design -> mark affected EMM as `"Non-estimable (empty cell)"` rather than extrapolating silently.

#### SC-B3.6, SC-B3.7 & SC-B3.8: Non-Spherical RM Post-Hoc Separation, Per-Comparison Means/*n* & Nonlinear Trend Split (`SP1.1`, `SP3.4`, `SP4.4`, `SP5.2`, `SP6.6`, `SP8.1`, `U6`)
- **Delivery** · [R40.11](../ROADMAP.md#r4011-qualify-post-hoc-families-and-trends)
- **Requirement:**
  - **Non-spherical RM post-hoc validity (`SC-B3.6`):** When sphericity is not assumed in repeated-measures ANOVA (default Greenhouse–Geisser or Huynh–Feldt, `SP4.4`), disable or explicitly separate pooled-MSE pairwise procedures that require sphericity (e.g., pooled-error Tukey/Fisher/Dunnett), computing valid per-pair within-subject difference SEs (`SE_pair = s_{d_{ab}} / sqrt(n)`) with Holm–Šídák / Holm–Bonferroni / Bonferroni / Šídák / Tukey-within-subject adjustments and naming the exact variance estimator used (`"Per-pair within-subject variance"` vs. `"Pooled residual MSE (assumes sphericity)"`).
  - **Self-contained comparison rows (`SC-B3.7`):** Every pairwise multiple-comparison row (ANOVA, RM, mixed, Kruskal–Wallis, row *t*-tests) MUST include `Mean 1`, `Mean 2` (or `Median 1`, `Median 2` for rank tests), `n₁`, and `n₂` alongside the contrast, SE, CI, and adjusted *P*/*q*.
  - **Linear vs. nonlinear trend split (`SC-B3.8`):** Orthogonal polynomial trend analysis across $k \ge 3$ ordered groups MUST partition $\text{SS}_{\text{between}} = \text{SS}_{\text{linear}} + \text{SS}_{\text{nonlinear}}$ ($\text{df}_{\text{linear}} = 1$, $\text{df}_{\text{nonlinear}} = k - 2$), reporting both $F_{\text{linear}}$ and departure-from-linearity $F_{\text{nonlinear}} = \frac{\text{SS}_{\text{nonlinear}} / (k - 2)}{\text{MS}_{\text{error}}}$ with *P*-values.
- **Citation:** Maxwell, Delaney & Kelley (2017), Ch. 11; Zar (2010), Ch. 10.
- **Degenerate Edge Cases:** $k = 2$ groups -> $\text{df}_{\text{nonlinear}} = 0$, omit nonlinear departure row with `"Requires ≥ 3 groups"`; unequal group spacing -> support user numeric level scores for orthogonal linear contrast weights.

---

### Workstream B4 — Linear, Deming, Logistic, Multiple Regression & ROC Enhancements (9 Capabilities)

#### SC-B4.1 & SC-B4.2: Deming Predicted *Y* with SE/CI, Slope *P*-Value & *X*-Intercept CI (`SP1.1`, `SP1.5`)
- **Delivery** · [R40.12](../ROADMAP.md#r4012-complete-deming-inference)
- **Requirement:** Extend Deming Model II regression (`crates/fit/src/linear.rs`) to report:
  1. Two-sided slope **P*-value** for $H_0: \beta_1 = 0$ via $t = \hat{\beta}_1 / \text{SE}_{\text{jack}}(\hat{\beta}_1)$ on $\nu = N - 2$,
  2. **X-intercept** $\hat{x}_{\text{int}} = -\hat{\beta}_0 / \hat{\beta}_1$ with delete-1 jackknife (or Fieller) $(1-\alpha)$ CI,
  3. **Predicted/interpolated *Y*** at chosen $x_0$: $\hat{y}(x_0) = \hat{\beta}_0 + \hat{\beta}_1 x_0$ with delete-1 jackknife SE $\text{SE}_{\text{jack}}(\hat{y}(x_0)) = \sqrt{\frac{N-1}{N}\sum_{i=1}^N \big(\hat{y}_{(-i)}(x_0) - \bar{\hat{y}}_{(\cdot)}(x_0)\big)^2}$ and $\hat{y}(x_0) \pm t_{\alpha/2,\, N-2}\,\text{SE}_{\text{jack}}$ CI.
- **Citation:** Deming (1943); Linnet (1990) *Clin. Chem.* 36:1093–1101; Linnet (1993) *Clin. Chem.* 39:424–432.
- **Degenerate Edge Cases:** $N < 4$ -> jackknife unstable, require $N \ge 3$ and note small-*n* fragility; $|\hat{\beta}_1| \le \varepsilon$ or slope CI spanning `0` -> omit X-intercept CI with `"Undefined: slope confidence interval includes zero"`; $\lambda \le 0$ -> typed `FitError::InvalidParameter`.

#### SC-B4.3, SC-B4.4 & SC-B4.5: Logistic & Multiple-Regression Data Summaries, Equations & Omitted-Intercept Warning (`SP5.2`, `SP8.1`, `SP10.3`)
- **Delivery** · [R40.13](../ROADMAP.md#r4013-explain-fitted-regression-datasets)
- **Requirement:**
  - **Simple logistic regression (`SC-B4.3`):** Report `Events per parameter (EPV)` $= \min(n_1, n_0) / p$ and the fitted model equation in both log-odds ($\operatorname{logit}(\hat{P}) = \hat{\beta}_0 + \hat{\beta}_1 X$) and probability ($\hat{P} = 1 / [1 + e^{-(\hat{\beta}_0 + \hat{\beta}_1 X)}]$) forms directly in the result sheet.
  - **Multiple regression data summary (`SC-B4.4`):** Across multiple linear, logistic, Poisson, and NB2 GLMs, emit a uniform `Data Summary` block reporting: `Rows analyzed`, `Rows skipped (missing/excluded)`, `Outcome counts` (events / non-events for logistic; zero-count frequency for Poisson/NB2), `Predictors`, `Estimated parameters (p)`, and `Cases / Events per parameter` (with `SP7.5` details-drawer note when EPV $< 10$; Peduzzi et al. 1996).
  - **Omitted-intercept warning (`SC-B4.5`):** Whenever a headless or command logistic regression spec sets `include_intercept: false`, emit an explicit factual warning in the result sheet and methods report noting that the log-odds baseline is forced through `0` ($\hat{P}(0) = 0.5$) and that null-model deviance/pseudo-$R^2$ conventions change accordingly.
- **Citation:** Hosmer, Lemeshow & Sturdivant (2013); Peduzzi et al. (1996) *J. Clin. Epidemiol.* 49:1373–1379.
- **Degenerate Edge Cases:** $p = 0$ -> `StatsError::InvalidParameter`; all-0 or all-1 outcome -> typed separation/constant-outcome error; non-convergence -> existing convergence warning preserved alongside any omitted-intercept warning.

#### SC-B4.6, SC-B4.7 & SC-B4.8: Regression AICc Model Weights, Profile vs. Wald CI Desktop Control & Consistent Null Log-Likelihood (`SP3.2`, `SP6.6`, `SP6.8`, `SP8.1`, `DP2.4`)
- **Delivery** · [R40.14](../ROADMAP.md#r4014-report-regression-model-comparisons)
- **Requirement:**
  - **AICc Akaike weights & evidence ratios (`SC-B4.6`):** Nested/non-nested regression model comparisons via AICc MUST report $\text{AIC}_{c,m}$, $\Delta\text{AIC}_c$, Akaike weights $w_m = \exp(-\Delta_m/2) / \sum_j \exp(-\Delta_j/2)$, and evidence ratio $\text{ER} = w_{\text{best}}/w_{\text{alt}}$ on identical analyzed rows, requiring one pre-specified comparison criterion (`SP3.2`) and strictly neutral `SP6.6` wording (`"Relative Akaike weight among candidate models"`).
  - **Profile-likelihood vs. Wald CI toggle (`SC-B4.7`):** Expose the engine's existing `ci_method` (`ProfileLikelihood` default vs. `AsymptoticWald`) under an `Advanced` disclosure in the desktop dialogs for multiple logistic, Poisson/NB2, and Cox models (`SP6.8`, `DP2.4`).
  - **Model & intercept-only negative log-likelihood (`SC-B4.8`):** Report both model log-likelihood $\ell(\hat{\beta})$ (and $-2\ell$) and intercept-only null log-likelihood $\ell_0$ (plus null $\text{AIC}_c$) uniformly across multiple linear, logistic, Poisson/NB2, and Cox regression results with zero dialog clutter.
- **Citation:** Burnham & Anderson (2004); Venzon & Moolgavkar (1988); McCullagh & Nelder (1989).
- **Degenerate Edge Cases:** $N \le K + 1$ -> AICc denominator $N - K - 1 \le 0$, omit AICc and Akaike weights with `"Undefined (N ≤ K + 1)"`; models compared on different complete-case rows (due to missing predictor in one model) -> restrict both models to identical complete-case intersection and report omitted-row count (`SP6.6`).

#### SC-B4.9: ROC Per-Cutoff Sensitivity/Specificity CIs & Exploratory Optimism-Bias Caveats (`SP1.1`, `SP3.2`, `SPD12`, `SPA26`)
- **Delivery** · [R40.15](../ROADMAP.md#r4015-inspect-roc-thresholds-and-companion-graphs)
- **Requirement:** Upgrade ROC curve analysis (`crates/stats-categorical/src/roc.rs`) to separate confirmatory and exploratory cutpoint inference cleanly:
  1. Support an optional **pre-specified cutpoint** input (confirmatory inference: Wilson score or Clopper–Pearson CI for sensitivity, specificity, and likelihood ratios at that pre-specified threshold).
  2. Label any data-driven cutpoint (such as maximum Youden's $J = \text{Sens} + \text{Spec} - 1$) explicitly as **`Exploratory (data-driven)`** with a factual optimism-bias note (`"Cutpoint selected from this sample; in-sample sensitivity and specificity tend to be optimistic and require external validation"`, Ewald 2006; `SPD12`).
  3. Offer optional pointwise Wilson score CIs for sensitivity and specificity at every cutoff in the cutoff table, explicitly labelled `"Pointwise marginal CIs (unadjusted across cutoffs)"`, and preserve clean multi-curve DeLong paired/unpaired AUC comparison compatibility.
- **Citation:** Ewald (2006) *J. Clin. Epidemiol.* 59:798–801; DeLong, DeLong & Clarke-Pearson (1988); Wilson (1927).
- **Degenerate Edge Cases:** Zero diseased or zero non-diseased subjects -> `StatsError::InsufficientSampleSize`; all scores tied -> $\text{AUC} = 0.5$, single cutoff; pre-specified cutpoint outside observed score range -> sensitivity/specificity `(0, 1)` or `(1, 0)` with exact Wilson bounds inside `[0, 1]`.

---

### Workstream B5 — Nonlinear Regression & Equation Library Reporting Enhancements (6 Capabilities)

#### SC-B5.1 & SC-B5.6: Dataset-Targeted User Equation Transparency (`SP8.1`, `SP10.3`, `U7`)
- **Delivery** · [R40.16](../ROADMAP.md#r4016-explain-equation-scope)
- **Requirement:**
  - When a dataset-scoped custom DSL equation (`<A> Y = ...`, `<B> Y = ...`) uses different parameter subsets across datasets (`SC-B5.1`), explicitly mark parameters not referenced by dataset $d$ as `"Not used in this dataset"` (distinct from `0` or blank).
  - When a dataset has no matching `<...>` equation rule (`SC-B5.6`), fail cleanly with a typed message naming the specific dataset (e.g., `"No equation defined for dataset 'C'"`) instead of a generic starting-values error.
- **Citation:** `crates/fit-models/src/dsl/`; `SP10.3`.
- **Degenerate Edge Cases:** Parameter referenced only in a dead branch or local variable -> static bytecode reachability per dataset determines active parameter set accurately.

#### SC-B5.2: Derived Time Constants $\tau$ Across Two- and Three-Phase Exponential Decay (`U3`, `SP1.1`)
- **Delivery** · [R40.17](../ROADMAP.md#r4017-report-decay-and-calibration-quantities)
- **Requirement:** Report derived time constants $\tau_j = 1 / K_j$ (e.g., `TauFast = 1 / KFast`, `TauSlow = 1 / KSlow`, `TauMed = 1 / KMed`) with exact monotonic bound-reversing CI propagation $[1/U_{K_j},\, 1/L_{K_j}]$ for two-phase and three-phase exponential decay built-ins, matching one- and two-phase association models.
- **Citation:** Motulsky & Christopoulos (2004).
- **Degenerate Edge Cases:** $K_j \le 0$ or lower CI bound $\le 0$ -> upper $\tau_j$ bound becomes `CiBound::Open` (`∞`) cleanly without sign flip.

#### SC-B5.3: Calibration Standard Back-Calculation & % Recovery (`SP6.6`, `U5`)
- **Delivery** · [R40.17](../ROADMAP.md#r4017-report-decay-and-calibration-quantities)
- **Requirement:** Add an optional `Calibration QC (Back-Calculated Standards)` result tab on nonlinear and linear standard-curve fits that solves $f(\hat{x}_i; \hat{\theta}) = y_i$ for each non-excluded standard $(x_i, y_i)$ using existing `interpolate_x_from_y`, reporting `Nominal X`, `Observed Y`, `Back-Calculated X`, and `% Recovery`:
  - Linear concentration $X$: $\%\text{Recovery} = 100 \cdot \hat{x}_i / x_i$.
  - Log-10 concentration $X$ (e.g., `log_agonist_*`, `log_inhibitor_*`): $\%\text{Recovery} = 100 \cdot 10^{\hat{x}_i - x_i}$.
- **Citation:** FDA/EMA Bioanalytical Method Validation; Sebaugh (2011).
- **Degenerate Edge Cases:** $x_i = 0$ on linear scale -> omit `% Recovery` with `"Undefined at nominal X = 0"`; observed $y_i$ outside fitted curve asymptotes -> mark `Back-Calculated X` as `"Out of curve range"` and omit `% Recovery`; non-monotonic curve -> report nearest root within monotonic span or mark `"Ambiguous (multiple roots)"`.

#### SC-B5.4 & SC-B5.5: Automatic Replicates Lack-of-Fit *F*-Test & Desktop Parameter Correlation Matrix (`SP6.3`, `SP6.6`, `DP2.5`)
- **Delivery** · [R40.18](../ROADMAP.md#r4018-report-fit-adequacy-and-dependence)
- **Requirement:**
  - **Automatic replicates lack-of-fit (`SC-B5.4`):** Whenever a nonlinear WLS/OLS fit has replicate *Y* values at shared *X* coordinates ($\text{df}_{\text{PE}} > 0$ and $\text{df}_{\text{LOF}} > 0$), automatically compute and emit the replicates lack-of-fit *F*-test and numeric *P*-value in the diagnostics table with zero added dialog clutter:
    $$\text{SS}_{\text{PE}} = \sum_{g} \sum_{j=1}^{n_g} w_{gj}(y_{gj} - \bar{y}_{w,g})^2, \quad \text{SS}_{\text{LOF}} = \text{SS}_{\text{res}} - \text{SS}_{\text{PE}}, \quad F_{\text{LOF}} = \frac{\text{SS}_{\text{LOF}} / \text{df}_{\text{LOF}}}{\text{SS}_{\text{PE}} / \text{df}_{\text{PE}}}$$
    where $\text{df}_{\text{PE}} = \sum_g (n_g - 1)$ and $\text{df}_{\text{LOF}} = \text{df}_{\text{res}} - \text{df}_{\text{PE}}$.
  - **Parameter correlation matrix on desktop (`SC-B5.5`):** Expose the normalized parameter correlation matrix $R_{jk} = \operatorname{Cov}_{jk} / \sqrt{\operatorname{Cov}_{jj}\operatorname{Cov}_{kk}} \in [-1, 1]$ in the desktop nonlinear fit Diagnostics tab (alongside optional raw covariance), highlighting pairs with $|r_{jk}| > 0.99$ (`SP6.3`).
- **Citation:** Draper & Smith (1998), Ch. 2; Motulsky & Christopoulos (2004); Bates & Watts (1988).
- **Degenerate Edge Cases:** $\text{SS}_{\text{PE}} = 0$ (identical replicates) -> omit *F*/*P* with `"Zero pure-error variance"`; $\text{df}_{\text{LOF}} \le 0$ -> omit with `"No lack-of-fit degrees of freedom"`; `RobustCauchy`, saturation or `PerfectFit` -> omit both lack-of-fit *F* and parameter correlation matrix with explanation (`SC-A4.4`).

---

### Workstream B6 — Survival & Cox Model Enhancements (7 Capabilities)

*(Boundary note: Per [`boundaries-and-non-goals.md` §3.5](boundaries-and-non-goals.md#35-not-an-estimator-proliferation-or-legacy-quirk-museum), CurveBook declines algebraically redundant reciprocal ratios such as automatic `1/HR` side-by-side columns; scientists obtain the reversed hazard ratio cleanly via explicit reference-group / contrast-direction selection, consistent with `SC-A1.3`, [`EW-A09`](02-everyday-desktop-workflows.md), and survival reference-cohort selection.)*

#### SC-B6.1: Confidence Interval for Harrell's *C* Concordance (`SP1.1`)
- **Delivery** · [R40.19](../ROADMAP.md#r4019-report-concordance-and-survival-populations)
- **Requirement:** Cox proportional hazards regression MUST pair Harrell's *C* concordance index with its standard error and `(1 − α)` confidence interval computed via U-statistic / infinitesimal jackknife variance over comparable risk pairs (matching R `survival::concordance`), clamped to $[0, 1]$.
- **Citation:** Harrell, Lee & Mark (1996) *Stat. Med.* 15:361–387; Newson (2006) *Stata J.* 6:309–334; Kang et al. (2015) *Stat. Med.* 34:685–703.
- **Degenerate Edge Cases:** Zero comparable pairs -> omit *C*, SE, and CI with explanation; $C \in \{0, 1\}$ (perfect concordance/separation) -> `SE = 0`, emit separation note rather than zero-width inferential CI.

#### SC-B6.2: Complete Cox Data Summary (Ties & Events per Parameter) (`SP5.2`, `SP7.5`, `SP8.1`)
- **Delivery** · [R40.19](../ROADMAP.md#r4019-report-concordance-and-survival-populations)
- **Requirement:** Extend the Cox data summary table to report: `Total rows`, `Analyzed subjects`, `Skipped / omitted rows` (with breakdown per `SC-A6.5`), `Events`, `Censored`, **`Tied event times` (count of event-time groups with $\ge 2$ events and total tied events)**, `Estimated parameters (p)`, and **`Events per parameter (EPV = Events / p)`** (surfacing the `SP7.5` sparse-event note in the details drawer when EPV $< 10$).
- **Citation:** Vittinghoff & McCulloch (2007) *Am. J. Epidemiol.* 165:710–718; Percie du Sert et al. (2020).
- **Degenerate Edge Cases:** $p = 0$ -> invalid model error; zero ties -> report `0` explicitly.

#### SC-B6.3: Per-Pair Event Counts in Pairwise Log-Rank (`SP1.1`, `SP1.4`, `SP5.2`, `SP8.6`)
- **Delivery** · [R40.19](../ROADMAP.md#r4019-report-concordance-and-survival-populations)
- **Requirement:** Pairwise log-rank tables MUST include `Events (Group 1)` and `Events (Group 2)` alongside the explicitly directed primary $\widehat{\text{HR}}$ (naming its reference direction, e.g., `A / B`, plus absolute RMST or median survival difference per `SP1.7`), $\chi^2$, raw *P*, Holm-adjusted *P* (`SPD15`), and per-group median survival.
- **Citation:** Mantel (1966); Royston & Parmar (2013).
- **Degenerate Edge Cases:** Zero events in one or both cohorts -> report `0` event count explicitly, emit $\widehat{\text{HR}}$/CI boundary note (`SP10.3`) without `NaN`, and mark unreached median survival as `"Undefined (not reached)"`.

#### SC-B6.4, SC-B6.5 & SC-B6.6: Staged Cox Model Comparison (LRT + Neutral AICc Weights) & Interaction Term Builder (`SP6.4`, `SP6.6`, `DP2.4`, `DP2.5`, `U13`)
- **Delivery** · [R40.20](../ROADMAP.md#r4020-compare-cox-models)
- **Requirement:**
  - **Staged Cox comparison (`SC-B6.4`, `SC-B6.5`):** Expose the engine's two-model Cox comparison (nested partial likelihood-ratio $\chi^2$ test and $\Delta\text{AIC}_c$ with Akaike weights $w_m$ and evidence ratios) inside a staged `Compare` section of the Cox desktop modal, enforcing identical analyzed subjects across both models and strictly neutral `SP6.6` wording (NEVER `"probability that the model is correct"`).
  - **Cox interaction term builder (`SC-B6.6`):** Wire a compact staged 2-way and 3-way interaction term builder into the Cox desktop modal backed by the existing formula engine (`crates/stats-survival/src/cox_ext.rs`), preserving main-effects simplicity on the primary tab (`DP2.4`).
- **Citation:** Cox (1972) *JRSS-B* 34:187–220; Burnham & Anderson (2004).
- **Degenerate Edge Cases:** Non-nested models selected for LRT -> disallow LRT with factual note and permit AICc comparison only; interaction causing rank deficiency / collinearity -> detect via QR/information rank check and report aliased term cleanly.

#### SC-B6.7: Cox Scaled Schoenfeld Residuals Table & Time-Transform Values (`SP1.7`, `SP8.1`, `SPA25`)
- **Delivery** · [R40.21](../ROADMAP.md#r4021-expose-proportional-hazards-evidence)
- **Requirement:** Cox proportional hazards regression (`crates/stats-survival/src/cox_ext.rs` / `cox_sheet.rs`) MUST emit a structured `Scaled Schoenfeld Residuals` result tab per model coefficient $\hat{\beta}_j$ indexed by event time $t_k$, Kaplan–Meier time $1 - \hat{S}(t_k)$, and event rank / row order — paired consistently with the existing Grambsch–Therneau score test. **Ownership split (`After 1.0` alignment):** `01` (`SC-B6.7`) owns computing and emitting the scaled Schoenfeld residual table and time-transform values in `crates/stats-survival`, while [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`FIG-B15`, `After 1.0`) owns rendering and desktop gallery exposure of `SchoenfeldResidualsPlot` (with horizontal $\hat{\beta}_j$ reference line `F5.4` and LOWESS visual guide `VP4.4`, `VP8.3`).
- **Definition & Formula:** At each event time $t_k$ ($k = 1, \dots, d$), let $s_k = x_{(k)} - \bar{x}(t_k; \hat{\beta})$ be the raw Schoenfeld residual (for Breslow/Efron ties, sum/average weighted covariate residuals per event) and $\widehat{\operatorname{Cov}}(\hat{\beta}) = \mathcal{I}(\hat{\beta})^{-1}$ the estimated parameter covariance. The scaled Schoenfeld residual vector is:
  $$s_k^* = \hat{\beta} + d \cdot \widehat{\operatorname{Cov}}(\hat{\beta})\, s_k$$
  paired with the Grambsch–Therneau (1994) $\chi^2$ score test for non-zero slope of $s_{k,j}^*$ against transformed time.
- **Citation:** Schoenfeld (1982) *Biometrika* 69:239–241; Grambsch & Therneau (1994) *Biometrika* 81:515–526 (`10.1093/biomet/81.3.515`).
- **Degenerate Edge Cases:** $d < 2$ events -> omit residual table and Grambsch–Therneau test with explicit note; singular information matrix / monotone likelihood (separation) -> omit scaled residuals with explicit note (`SP10.3`); tied event times -> emit one residual per event consistent with the selected tie method (`Breslow`, `Efron`, `Exact`).

---

### Workstream B7 — Multivariate (PCA & Clustering) & Prospective Power Enhancements (11 Capabilities)

#### SC-B7.1, SC-B7.2 & SC-B7.3: PCA Data Summary & Unified Variance-Scaled Loadings vs. Unit-Norm Eigenvectors (`SP5.2`, `SP8.1`, `DP2.5`)
- **Delivery** · [R40.22](../ROADMAP.md#r4022-link-pca-outputs-and-figures)
- **Requirement:**
  - **PCA data summary (`SC-B7.1`):** Emit a compact `PCA Data Summary` block listing `Variables (p)`, `Total rows`, `Analyzed rows (complete cases)`, `Omitted/missing rows`, `Scaling` (correlation/standardized vs. covariance/centered), `Retention rule` (Kaiser, Horn parallel analysis, cumulative %, or fixed), and `Retained components (k)`.
  - **True loadings vs. eigenvectors (`SC-B7.2`, `SC-B7.3`):** Consolidate PCA component tables without duplication so terminology is scientifically exact:
    - **`Loadings (Retained PCs)`:** variance-scaled loadings $l_{ij} = \sqrt{\lambda_j}\, v_{ij}$ for the $k$ retained components (equal to Pearson correlation between variable $i$ and PC $j$ under correlation-matrix PCA), with variable communalities $h_i^2 = \sum_{j=1}^k l_{ij}^2$.
    - **`Eigenvectors (Unit-Norm)`:** unit-norm right singular vectors $v_j$ ($\|v_j\|_2 = 1$), clearly labelled as unit-norm weights rather than loadings.
- **Citation:** Jolliffe (2002), *Principal Component Analysis* (2nd ed.), Ch. 2; Horn (1965) *Psychometrika* 30:179–185.
- **Degenerate Edge Cases:** Zero-variance variable under standardized (correlation) PCA -> flag constant variable and exclude or return typed error rather than `0/0` NaN; $n \le 1$ complete rows -> `StatsError::InsufficientSampleSize`; rank $< p$ -> zero eigenvalues yield zero loadings cleanly.

#### SC-B7.4, SC-B7.5, SC-B7.6, SC-B7.7 & SC-B7.8: Clustering Scaling, Reproducible Seed, Target-*K* Cut & Column Distance Matrix (`SP5.1`, `SP8.1`, `SP8.7`, `DP2.4`, `DP2.5`)
- **Delivery** · [R40.23](../ROADMAP.md#r4023-reproduce-clustering-inputs), [R40.24](../ROADMAP.md#r4024-inspect-cluster-solutions)
- **Requirement:**
  - **User-specified K-means seed (`SC-B7.4`):** Allow user-specified integer seed (`1..=2^53−1`) alongside the recorded deterministic default seed, displayed in K-means results and methods report (`SP8.1`, `SP8.7`).
  - **Scaling for Hierarchical (`SC-B7.5`) and K-Means (`SC-B7.6`):** Support explicit `Raw` (none), `Centred` ($x - \bar{x}$), and `Standardised` ($(x - \bar{x})/s$) preprocessing — column-wise for K-means, and independently selectable row-wise and/or column-wise for hierarchical clustering/heatmaps — recording the exact scaling applied (`SP5.1`).
  - **Hierarchical cut by cluster count *K* (`SC-B7.7`):** Allow defining hierarchical clusters by target cluster count $K \in [1, n]$ alongside dendrogram cut height $h$, reporting the implied cut-height interval $[h_{\text{low}}, h_{\text{high}})$ and deterministic alphabetical cluster-label normalization.
  - **Column-to-column distance matrix (`SC-B7.8`):** Support emitting column-to-column distance matrices (under an `Advanced` option) alongside row-to-row distances to support attached column dendrograms without cluttering primary row-clustering sheets (`DP2.4`).
- **Citation:** Hartigan & Wong (1979) *Appl. Stat.* 28:100–108; Kaufman & Rousseeuw (1990); Everitt et al. (2011).
- **Degenerate Edge Cases:** Constant column/row under `Standardised` scaling -> omit division by zero, emit explicit `"Constant feature (zero SD)"` note (`SP10.3`); $K > n_{\text{unique}}$ -> clamp/reject with typed error; missing cells -> explicit complete-case omission count reported (`SP5.2`).

#### SC-B7.9: Nested Variance-Component Effect-Size Calculator in Power Studio (`SP11.1`, `DP2.4`)
- **Delivery** · [R40.25](../ROADMAP.md#r4025-extend-prospective-study-planning)
- **Requirement:** Under Power Studio's staged `Advanced` effect-size helper (alongside existing means/SDs and paired-correlation calculators), accept nested design variance components — between-unit SD ($\sigma_u$), within-unit technical SD ($\sigma_e$), and technical replicates per unit ($m$) — to compute effective unit-level variance $\sigma_{\text{eff}}^2 = \sigma_u^2 + \sigma_e^2 / m$, intraclass correlation $\text{ICC} = \sigma_u^2 / (\sigma_u^2 + \sigma_e^2)$, and design-matched effect size $d_{\text{unit}} = \Delta / \sigma_{\text{eff}}$ for unit-level sample-size planning (`SP3.6`).
- **Citation:** Donner & Klar (2000), *Design and Analysis of Cluster Randomization Trials*; Lazic et al. (2018).
- **Degenerate Edge Cases:** $m < 1$ or $\sigma_u < 0$ or $\sigma_e < 0$ or $\sigma_u = \sigma_e = 0$ -> inline validation error; $\sigma_u = 0, \sigma_e > 0$ -> $\text{ICC} = 0$, note that unit-level assumption still governs experimental independence.

#### SC-B7.10: Minimum Detectable Effect (MDE) Table Across Varying Sample Size and Power (`SP11.1`)
- **Delivery** · [R40.25](../ROADMAP.md#r4025-extend-prospective-study-planning)
- **Requirement:** Extend prospective power output (additive `1.x` enhancement in Power Studio) to emit a 2D **Minimum Detectable Effect (MDE) Table** tabulating MDE (in both raw units and standardized effect size where applicable) across a grid of planned sample sizes $n \in \{n_{\min}, \dots, n_{\max}\}$ (rows) × target power levels (e.g., `0.70, 0.80, 0.90, 0.95`, columns) at the configured $\alpha$ and allocation ratio, paired with corresponding Type M exaggeration ratios for any user-supplied external effect size.
- **Definition:** For each $(n, 1-\beta)$ cell, solve $\text{Power}(\Delta; n, \alpha, \sigma, r) = 1 - \beta$ for $\Delta > 0$ via safeguarded Brent–Dekker root-finding (`curvebook-math`) using exact noncentral-*t* / noncentral-*F* / noncentral-$\chi^2$ / Jan–Shieh Welch distributions.
- **Citation:** Lenth (1989, AS 243); Gelman & Carlin (2014).
- **Degenerate Edge Cases:** $n$ too small for valid df -> mark cell `"Undefined (n too small)"`; $\text{target power} \le \alpha$ -> omit cell with note; non-convergent extreme tail -> bounded bracket check returning typed error, never infinite loop.

#### SC-B7.11: Clarify Prospective Power Labels and Integer Rounding (`SP11.1`, `SPD8`, `SP10.2`)
- **Delivery** · [R40.25](../ROADMAP.md#r4025-extend-prospective-study-planning)
- **Requirement:** Complete the remaining minor `SPD8` cleanup after core `"Power at n = ..."` / `"Power at n₁ = ..., n₂ = ..."` wording and `POWER_PLANNING_ONLY_NOTE` shipped on `main` (`crates/stats-power/src/power/mod.rs:532-558` and desktop Power Studio):
  1. Honour the R39.31 compatibility decision. Keep the published `AchievedPower` key readable after a rerun and available to consumers of the original output shape. A clearer label or additive alias must not break hooks or double-count a statistic. Verify legacy outputs and saved expressions.
  2. Explain integer rounding in Power Studio and headless results using localised wording. State the actual planned N and resulting power. Only say power exceeds the target if it does. Omit the rounding explanation when the solution is already integral.
- **Citation:** Hoenig & Heisey (2001) *Am. Stat.* 55:19–24; Greenland et al. (2016); Gelman & Carlin (2014).
- **Degenerate Edge Cases:** Exact integer $N$ where prospective power equals target within $10^{-12}$ -> still label `"Power at n = <N>"`; target power $\le \alpha$ or $\ge 1$ -> typed `StatsError::InvalidParameter`.

---

### Workstream B8 — Diagnostic Figures, Interval Parity & Live-Linked Equation/Value Annotations (10 Capabilities)

#### SC-B8.1, SC-B8.2, SC-B8.3 & SC-B8.4: Parameter Correlation Heatmap, PCA Parallel-Analysis Scree, RM All-Pairs/Log-Ratio Contrast Plots & Residual-vs-Row-Order Plot (`VP2.2`, `VP3.2`, `VP4.3`, `VP4.4`, `VP8.3`, `F4.13`, `F5.4`, `VPD6`)
- **Delivery** · [R38.21](../ROADMAP.md#r3821-extend-estimation-to-eligible-comparisons), [R38.23](../ROADMAP.md#r3823-inspect-fit-diagnostics-and-comparison-sources), [R40.18](../ROADMAP.md#r4018-report-fit-adequacy-and-dependence), [R40.22](../ROADMAP.md#r4022-link-pca-outputs-and-figures)
- **Requirement:**
  - **Parameter correlation heatmap (`SC-B8.1`):** Expose existing engine `ParameterCorrelationHeatmap` in desktop Graph Chooser using a diverging colour map centred strictly at `0` over `[-1, +1]` (`F4.13`), with optional numeric cell labels.
  - **PCA scree + Horn parallel analysis (`SC-B8.2`):** Overlay Horn (1965) parallel-analysis null eigenvalues (mean and 95th percentile from recorded deterministic seed) as a visually distinct reference series (`VP8.3`) on the PCA scree plot so the retention crossing is directly visible.
  - **Repeated-measures difference & log-ratio contrast plots (`SC-B8.3`):** Extend the paired-difference and multi-comparison CI contrast views (canonically specified in [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) `FIG-A3` and `FIG-A4`) to plot all-pairs repeated-measures differences against `0` and multiplicative log-ratio designs against `1` (log axis, `VP3.2`) with matching within-subject CIs.
  - **Residual vs. row order (`SC-B8.4`):** Expose existing engine `ResidualVsRowPlot` in the desktop diagnostic chooser across regression and ANOVA to reveal serial drift and run-order autocorrelation.
- **Citation:** Horn (1965); Crameri, Shephard & Heron (2020); `F4.13`, `F5.4`.
- **Degenerate Edge Cases:** Single-parameter model -> correlation heatmap trivial `1×1`, note in UI; non-positive values in ratio design -> block log-ratio plot with explicit domain message.

#### SC-B8.5, SC-B8.6 & SC-B8.7: Box-Plot Whisker/Outlier Definition, Selectable CI Level & XY Median+CI Error Bars (`VP1.1`, `VP1.3`, `VP4.1`, `VP4.2`, `F4.5`, `DP1`)
- **Delivery** · [R40.26](../ROADMAP.md#r4026-choose-descriptive-intervals-and-box-rules)
- **Requirement:**
  - **Box-plot whisker & point selector (`SC-B8.5`):** Expose the engine's whisker and outlier point policy (`Tukey 1.5×IQR`, `Min–Max`, `5–95th`, `10–90th`, `1–99th` percentiles; `Show all points` vs. `Outliers only` vs. `Box only`) with mandatory `F4.5` legend/caption naming of the exact whisker/outlier rule.
  - **Selectable mean CI level on error bars (`SC-B8.6`):** Generalize fixed 95% CI error bars to support selectable confidence levels (`90%`, `95%`, `99%`, or custom `ConfidenceLevel`) automatically updating the `F4.5`/`VP4.1` legend/caption label (e.g., `"Mean with 99% CI"`).
  - **XY median with exact binomial CI (`SC-B8.7`):** Support `Median + Confidence Interval` error bars on XY replicate graphs (using exact binomial order-statistic intervals matching column/grouped graphs, disclosing actual coverage when discrete; `VP4.2`).
- **Citation:** Tukey (1977); Cumming, Fidler & Vaux (2007); `F4.5`.
- **Degenerate Edge Cases:** $n < 3$ on XY median+CI -> omit CI bar at that *X* and count under undrawn error-bar notice ([`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) `FIG-A9`).

#### SC-B8.8, SC-B8.9 & SC-B8.10: Live-Linked Equation Paste, Live-Linked Result Token Paste & Symbolic TeX Copy (`VP8.2`, [`design-philosophy.md` §1.2](../design-philosophy.md#12-cognitive-foundations), `DP1`, `DP4.4`, `DP5`, `DP6`, `SP8.1`, `U13`)
- **Delivery** · [R40.27](../ROADMAP.md#r4027-reuse-fitted-equations-and-values)
- **Requirement:**
  - **Copy & paste fitted equation onto graph (`SC-B8.8`):** Add `"Copy fitted equation"` in regression/curve-fit result sheets; pasting onto a graph creates a live-linked equation annotation bound to the source `ResultSheet` that updates automatically on recalculation (`VP8.2`).
  - **Paste single result value as live link or static text (`SC-B8.9`):** Copying a scalar cell from any `ResultSheet` preserves its internal `(ResultSheetId, TabKey, CellKey)` token on CurveBook's clipboard payload alongside plain text; pasting onto a graph offers a lightweight non-blocking choice (`"Paste as live link"` vs. `"Paste as static text"`), keeping live callouts visually distinguishable in the inspector (`F4.6`, `VP8.2`).
  - **Copy symbolic TeX source (`SC-B8.10`):** Add a `"Copy TeX"` button directly beside the symbolic model equation preview (powered by `curvebook-fit-models` Knuth TeX formatter) for direct manuscript reproducibility.
- **Citation:** `VP8.2`, `F4.6`, `DP6`.
- **Degenerate Edge Cases:** Source result sheet deleted -> live-linked token freezes at last value with `"Unlinked source"` badge rather than blanking or crashing; pasting into external OS app -> places clean formatted plain text on OS clipboard.

---

## 5. Architecture, Headless Engine, Schema & Desktop UX Contract

All Pillar 1 capabilities MUST adhere strictly to CurveBook's `L0`–`L7` workspace layers (`cargo xtask layers`) and headless-first mutation architecture (`AGENTS.md` §3).

### 5.1 Crate Ownership Matrix

| Layer | Crate(s) | Pillar 1 Responsibilities |
|---|---|---|
| `L0` | `curvebook-math` | Tail-safe `cdf`/`sf`/`ln_sf`, Neumaier sum, Cole (2015) SE-aware rounding formatter helper, exact noncentral distributions, Brent–Dekker MDE solver, Fisher-*z* / Bonett–Wright helpers. |
| `L1` | `curvebook-doc` | Typed analysis spec fields (`MultiplicitySpec`, `SurvivalAnalysisSpec` text status codes & table scale/orientation, `RocSpec` pre-specified cutpoint, `ClusteringSpec` scaling/seed/cut-*K*, `AreaUnderCurveSpec` below-baseline toggle, `ErrorBarSpec` arbitrary CI level, `FitStatus::PerfectFit`; `FitStatus::NotFitted` already shipped in PR `#763`). Update `ALL_ANALYSIS_DESCRIPTORS`, `kind_first_non_finite_float`, and `ALL_STATISTICAL_DEFAULT_RATIONALES`. *(Figure-specific `GraphSheet` freeze and bracket specs live under [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md).)* |
| `L2` | `curvebook-stats`, `curvebook-stats-core`, `curvebook-stats-anova`, `curvebook-stats-categorical`, `curvebook-stats-power`, `curvebook-stats-regression`, `curvebook-stats-multivariate`, `curvebook-stats-survival` | All statistical computations, model-appropriate residual definitions & Shapiro–Wilk calibration caveats, exact Wilcoxon/Friedman DP, 2×2 interaction contrast, EMMs, cell/marginal means, apparent (in-sample) vs. external DeLong ROC inference in logistic regression, Harrell's *C* CI, scaled Schoenfeld residual table (`SC-B6.7`), Greenwood SE & negative-time accounting, `SP5.4` manual-exclusion sensitivity comparisons (`R26.12`), MDE tables, PCA variance-scaled loadings. |
| `L2` | `curvebook-fit-models`, `curvebook-fit` | Linear Y-intercept CI / unconditional df/counts/equation, Deming prediction & X-intercept CI, one-site $K_i$, decay $\tau$, separate saturation and numerical resolution from `FitStatus::PerfectFit`, band suppression, automatic lack-of-fit, back-calculated standards, dataset-scoped parameter usage diagnostics, TeX copy output. |
| `L2` | `curvebook-transform-curve`, `curvebook-transform` | AUC tied-*X* warning, below-baseline peaks, qualifying peak area, Nedelman–Bailer CI, nonlinear transform SD/SEM `Omit` policy. |
| `L2` | `curvebook-chart-core`, `curvebook-chart` | `ResidualVsRowPlot`, `ParameterCorrelationHeatmap`, PCA scree parallel-analysis overlay, RM all-pairs/log-ratio contrast plots, selectable CI-level and XY median+CI error bars, live equation/value annotations. *(Core figure defaults, SuperPlots, diagnostic plot rendering & gallery exposure for `ActualVsPredictedPlot` / `HomoscedasticityPlot` / `ResidualNormalQq` [`FIG-A5`] and `SchoenfeldResidualsPlot` [`FIG-B15`], brackets/CLDs, omission banners, and `GraphSheet` freezing are owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md).)* |
| `L3` | `curvebook-format-core`, `curvebook-format`, `curvebook-methods-report` | Forward schema migrations (`MIGRATION_STEPS`, `PREFERENCES_MIGRATION_STEPS`), `preferences.json` display-precision & *P*-value format keys (`preferences_schema()`), ICMJE/ARRIVE methods-report parity (`SP8.1`–`SP8.7`, `SP5.4`, `SPD6`, `SPD12`, `SPD15`, `SPD17`, `SPD19`). |
| `L5` | `curvebook-engine`, `curvebook-ui-nav` | `Session::execute` / `Session::execute_typed` handlers, DAG invalidation, read-only background `SensitivityComparisonReport` command (`R26.12`), `UI_COMMANDS` entries with verified `HeadlessReach`. |
| `L6` | `curvebook-ui-egui`, `curvebook-mcp`, `curvebook-i18n` | Staged `FormCtx` dialogs (`DP2.4`, `DP2.5`), Graph Chooser diagnostic entries, copy/paste live tokens & TeX, Power Studio unequal-allocation & MDE views, AccessKit spatial/live-region parity (`I9.1`), and full translations in `crates/i18n/locales/catalog.tsv`. |

### 5.2 Headless Engine Seams & Command Contracts

Every user-facing mutation MUST execute through `Session::execute` / `Session::execute_typed` using existing canonical command seams (no parallel wrappers, no direct UI mutation of `Project`):
- **Analysis execution & updates:** `analysis.add`, `analysis.run`, `analysis.updateParams`, `stats.run`, `fit.run`, `transform.run` — extended strictly via typed backward-compatible serde fields (`#[serde(default)]`) on existing spec structs so wire JSON schemas stay additive.
- **Diagnostic graphs & live result annotations:** `graph.setKind`, `graph.setSpec`, `graph.setSeries`, `graph.setRegressionOverlay`, `graph.addAnnotation` (supporting live-linked `ResultToken` and `FittedEquation` payloads). *(Comparison brackets, CLDs, advisories, and `GraphSheet` freezing seams are specified in [`03-scientific-figure-essentials.md` §5.2](03-scientific-figure-essentials.md#52-headless-first-engine-seams-sessionexecute).)*
- **Reporting & sensitivity:** `result.generateReport`, and the read-only non-persisted manual-exclusion sensitivity command (`R26.12`, [`04-1x-compatibility-and-extensibility.md` §4.4.2](04-1x-compatibility-and-extensibility.md#442-unified-analysis-sensitivity-comparison-framework-sp54)).
- **UI commands (`UI_COMMANDS` in `crates/ui-nav/src/ui_commands/mod.rs`):** Every new desktop action (e.g., Copy fitted equation, Copy TeX source, Paste live result token) MUST declare accurate `HeadlessReach` (`Engine(&[...])`, `Partial(&[...])`, or `NeedsWindow` for clipboard copy) verified by `crates/mcp` registry parity tests.
- **Regeneration gates:** Any spec/command/preference schema change MUST regenerate `docs/commands.md` (`cargo xtask commands`) and `docs/schemas/*.schema.json` (`cargo xtask schemas`).

### 5.3 Schema Migration & Saved-Project Preservation (`SP4.3`, `F2.11`)

- All newly added fields on persisted `AnalysisKind` specs, `ResultSheet` tabs, `GraphSpec`, and `WorkspacePreferences` MUST use `#[serde(default)]` representing the **legacy behavior** when deserializing pre-migration files, while constructor helpers (`::new_default(...)`) populate the new Before 1.0 (`Pre-1.0`) / After 1.0 (`1.x`) defaults for newly created items.
- Bump `CURRENT_SCHEMA_VERSION` / `CURRENT_PREFERENCES_VERSION` and append deterministic `VersionStep` entries to `MIGRATION_STEPS` (`crates/format-core/src/archive/migration.rs`) or `PREFERENCES_MIGRATION_STEPS` (`crates/format/src/versioned.rs`) whenever a persisted structural shape changes (e.g., `WorkspacePreferences` precision defaults or new persisted `AnalysisSpec` fields).
- Opening a file written by a newer unsupported schema version MUST fail safely with a typed `FormatError` without overwriting disk state (`docs/file-formats.md`).

### 5.4 Desktop UX, `DP2.5` Restraint, AccessKit & Localization

- **Zero routine-workflow bloat (`DP2.5`, `U13`):** Automatic reporting improvements (`SC-A1.1`–`A1.10`, `SC-A2.1`, `SC-A4.1`–`A4.6`, `SC-A5.1`, `SC-A6.1`–`A6.2`, `SC-A6.5`, `SC-B3.1`–`B3.5`, `SC-B4.3`–`B4.4`, `SC-B4.8`, `SC-B5.4`) MUST add **zero** controls to primary setup tabs. Specialist controls (`SC-B4.7` CI method, `SC-B6.4`/`B6.6` Cox compare & interactions, `SC-B7.8` column distances, `SC-B7.9` variance-component power) MUST live inside collapsed `Advanced` / secondary sections with an indicator dot whenever a non-default value is active (`DP2.5` #3).
- **Non-blocking, non-lecturing alerts (`SP10.1`–`SP10.3`):** Routine universal caveats (`SP7.5` small-*n*, `SP8.3` uncheckable assumptions, `SC-B4.4` low EPV) belong in the result details drawer and methods report — never as repetitive result-sheet banners. Data-integrity omission counts remain visually and semantically distinct from dismissible style advisories (per [`03-scientific-figure-essentials.md` `FIG-A9`](03-scientific-figure-essentials.md#33-inference-integrity-fit-boundaries--data-loss-warnings)).
- **Accessibility (`DP7`, `interface-design.md` §9.1):** Every new modal control, diagnostic chooser item, and sensitivity-comparison disclosure MUST use `FormCtx` with unique `AccessKit` labels, roles, states, and keyboard traversal; 2D diagnostic graph overlays MUST project into `ui.inspect` and screen-reader figure descriptions (`VP7.3`) in logical reading order.
- **Localization:** Every new user-facing string, status label, caption template, and `UI_COMMANDS` entry MUST be added to `crates/i18n/locales/catalog.tsv` across all registered locales (`cargo xtask i18n-report` = 0 missing keys) and absorb 2×–3× translation expansion without truncation or overlap (`DP3`).

---

## 6. Verification & Oracle Plan

Every workstream MUST pass four layered verification gates before merge (`AGENTS.md` §1 & §3):

### 6.1 `D1` Independent Numerical Oracles & Tolerances

Validate all new/updated calculations against independent R (`4.6.x`), SciPy/statsmodels, or NIST StRD reference vectors in each owning crate's canonical integration suite (`tests/core_suite/main.rs` or `tests/<crate>_suite/main.rs` — never extra top-level test binaries or wave-named files):

| Domain | Independent Oracle | Target Tolerance |
|---|---|---|
| 2×2 interaction contrast, EMMs, cell/marginal means, $\eta^2_G$, trend split | R `stats::aov`, `emmeans::emmeans`, `afex::aov_ez` | Relative $\le 10^{-10}$ (estimates/SE/F/df), absolute $\le 10^{-10}$ (*P*) |
| Greenhouse–Geisser $\hat{\varepsilon}$ & adjusted df (2-/3-way RM) | R `car::Anova` / `afex` | Relative $\le 10^{-10}$ |
| Pearson & Spearman CIs; logistic apparent (in-sample) vs. external DeLong ROC inference | R `cor.test`, Bonett–Wright formula, `pROC::roc` / `ci.auc` (external scores; in-sample inferential CI & *P* omitted; constant-prob `AUC = 0.5` + `None` CI) | Relative $\le 10^{-9}$ |
| Exact Wilcoxon signed-rank (ties/zeros) & exact Friedman *P* | R `coin::wilcoxsign_test`, `exactRankTests`, `coin::friedman_test` / Odeh tables | Absolute $\le 10^{-12}$ (exact), $\le 10^{-9}$ (asymptotic) |
| Contingency $\text{LR}_+$/$\text{LR}_-$ Koopman CI, $\phi$/Cramér's *V* CI | Independent Koopman root solver / R `PropCIs` & `DescTools` | Relative $\le 10^{-8}$ |
| Ordinary linear intercept CI & df; Deming prediction/X-intercept CI | NIST StRD `Norris`/`Pontius`; R `lm`, `mcr::mcreg` (jackknife) | LRE $\ge 10$ (linear), relative $\le 10^{-8}$ (Deming) |
| Nonlinear $K_i$, $\tau$, lack-of-fit *F*, back-calculation, `PerfectFit` | NIST StRD nonlinear suite; R `drc` / `nls` | LRE $\ge 6.5$ estimates, $\ge 5.0$ SEs, relative $\le 10^{-8}$ derived/LOF |
| Kaplan–Meier Greenwood SE & deliberate `None` boundary CI at $S(t) \in \{0,1\}$ (`km.rs:355` fix), scaled Schoenfeld residuals (`SC-B6.7`), Harrell's *C* CI, Cox EPV & AICc | R `survival::survfit` *(pinned strictly to interior $0 < S(t) < 1$ plus dedicated boundary checks verifying deliberate departure from R's `[1, 1]` at $S(t) = 1$: `None` + `SP10.3` at both $S(t) \in \{0, 1\}$)*, `coxph`, `cox.zph`, `concordance` | Relative $\le 10^{-9}$ (KM interior/Schoenfeld/C), $\le 10^{-10}$ (AICc/weights); `None` CI + `SP10.3` note at $S(t) \in \{0, 1\}$ |
| Prospective MDE grid, unequal allocation, nested variance components | R `pwr`, `TOSTER`, Jan & Shieh (2011) exact quadrature | Relative $\le 10^{-8}$ (MDE/power), exact integer *N* |
| PCA variance-scaled loadings vs. eigenvectors, ECDF/DKW, AUC Nedelman CI | R `prcomp`, `stats::ecdf`, Bailer/Nedelman analytical oracle | Relative $\le 10^{-10}$ |
| Cole (2015) SE-aware rounding & `PValueFormat` | Table-driven exact string oracle across boundary half-up/subnormal cases | Exact string match; stored `f64` unchanged bit-for-bit |

### 6.2 Degenerate Edge-Case & Property (`proptest!`) Suite

Every numerical module MUST include property and hostile-input tests confirming zero panics and typed error/omission behavior under:
- `NaN`, `+Inf`, `-Inf`, `-0.0`, empty inputs (`n = 0`), singletons (`n = 1`, `n = 2`),
- Zero-variance / constant columns, exact ties across all values, zero margins / perfect separation in contingency and logistic/Cox models,
- Negative survival times, blank rows, unrecognized status codes,
- Singular Jacobians, active box bounds, underdetermination, saturation, exact positive-df fits and near-exact noisy fits across measurement units (`SC-A4.6`),
- Permutation invariance of unordered group rows, scale invariance of dimensionless statistics ($t, F, r, \rho, \eta^2_G, P$), and bit-identical determinism for fixed-seed simulations/K-means (`SP8.1`, `SP8.7`).

### 6.3 Reopen-vs-Rerun Compatibility Suite (`SP4.3`, `F2.11`)

Add checked-in pre-change fixture tests verifying:
1. **Reopen invariance:** Opening a saved project with legacy defaults (e.g., KM `MultiplicityMethod::None`, Student *t*, pre-v12 figure archives, or legacy `"Pass"` checklist entries deserialized via `#[serde(alias = "Pass")]` to `ChecklistStatus::Info`) preserves every stored number, tab, and valid `v1.0.0+` rendered figure unchanged.
2. **New-analysis defaults:** Creating a fresh analysis/graph on the same data activates Before 1.0 (`Pre-1.0`) / After 1.0 (`1.x`) defaults (KM Holm for $\ge 3$ cohorts, model-appropriate residual Shapiro–Wilk, Greenwood SE, per-group descriptives, SE-aware display formatting).
3. **Recalculate stability:** Rerunning an unchanged analysis reproduces identical results on the same platform within the release (`SP8.1`).

### 6.4 Human-Path GUI Workflow & Accessibility Verification

For every desktop-facing capability (diagnostic graph chooser, Power Studio unequal allocation & MDE table, Cox staged compare/interactions, manual-exclusion sensitivity disclosure, live-linked equation/value paste, TeX copy, unified precision preferences, box/error-bar controls):
- Add five-stage `WorkflowRun` tests (`Create -> Enter -> Configure -> Verify -> LiveEdit`) in `crates/ui-egui/tests/human_wf_suite/` comparing GUI outputs against a fresh headless `Session` (`docs/extending.md#writing-a-workflow-test`), enforcing zero shortcut bypasses, `< 50 ms` input-to-paint latency, and cross-locale (`en` + Beta locales) zero-overlap layout invariants.
- Whenever capturing `ui_screenshot` / `ui.screenshot` to verify diagnostic figure overlays or staged modals, pair it with `ui_inspect` / `ui.inspect` on the exact same state and verify all `docs/interface-design.md` §9.1 accessibility checks.
- Run workspace hygiene gates before PR: `cargo xtask ci quick` (`--transitive` for `curvebook-doc`/`curvebook-engine` changes), `cargo xtask commands --check`, `cargo xtask schemas --check`, `cargo xtask i18n-report`, `cargo xtask citations`, `cargo xtask brands`, and `cargo xtask cleanroom`.
