# Implementation Plan: Adopting CurveBook's Statistical Philosophy (draft)

> **Draft low-level implementation plan.** Translates the high-level product scope in [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md) into concrete PR slices, crate touchpoints, schema migrations, and verification commands for [`statistical-philosophy.md`](statistical-philosophy.md) (`SPA1`–`SPA28`, `SPD1`–`SPD16`, and decisions 1–15 in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md)). Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).
>
> **Division of ownership:** Product rationale, user-facing feature descriptions, and the deferred backlog live in [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md). This file owns engineering execution under the same wave IDs (`Phase 0`, `Wave 1`, `Wave 2a`, `Wave 2b`, `Wave 3`, `Wave 4`, `Wave 5`).

## Execution Architecture

Work is broken into small, independently reviewable PRs (one roadmap item / concern per PR, per [`AGENTS.md §3`](../AGENTS.md#3-working-defaults-should)). Every default change separates **reopening** saved `.curvebook` output from **rerunning** unchanged analyses (`SP4.3`, `SP8.1`, decision 15, [`file-formats.md`](file-formats.md)).

### Key Technical Guardrails

- **Schema v13 backward-reproducibility guard (Wave 2a):** Several persisted enums (`OneWayMethod`, `MultiplicityMethod`, `ErrorBarMetric`, `SurvivalAnalysisSpec::KaplanMeier::rmst_horizon`) currently rely on `#[default]` / `#[serde(default, skip_serializing_if = "is_default")]` or omit derived-horizon provenance. Changing `#[default]` in place would silently alter reloaded legacy `.curvebook` files—violating `SP4.3` and [`file-formats.md`](file-formats.md). Strategy: bump `CURRENT_SCHEMA_VERSION` (`12` → `13`), materialise explicit legacy values (`OrdinaryAnova`, `MultiplicityMethod::None`, `ErrorBarMetric::Sd`, `UnpairedT`, and legacy data-derived RMST $\tau$ provenance) when migrating `schema_version <= 12`, and always serialise the chosen method and any resampling seed explicitly in v13+. New-analysis defaults live in dedicated `default_for_new_analysis()` constructors and UI dialog initialisers.
- **Reopening vs. rerunning boundaries (`SP8.1`, decision 15):** **Reopening** always displays exact stored results and executed methods across versions; **rerunning** an unchanged analysis produces identical outputs on the same platform within a release (and within documented tolerance across platforms), with explicit seeds recorded for resampling and version/algorithm changes noted across releases.
- **Welch-only ANOVA (`SP4.2`, decision 14):** Add a dedicated `OneWayMethod::WelchAnova` as the single primary omnibus default for new analyses (Delacre et al., 2019), keeping `BrownForsytheAndWelch` for saved projects and explicit sensitivity comparisons naming a primary test.
- **Open engineering calls before later waves:** (1) Wave 4 `SPD10`: choose between analytic sandwich/information-type covariance (Ritz et al., 2015, p. 7) vs. `r ≥ 10,000` design-matched residual bootstrap (Hesterberg, 2015, §§3.6, 5.1); (2) Wave 4 provisional `SP6.5`/`SP6.6`: verify remaining Motulsky & Christopoulos (2004) passages before enforcing hard behavioural locks; (3) Wave 5 `R26.15`: document and surface the relationship between Power Studio's existing exact noncentral-*t* power and Gelman & Carlin's shifted central-*t* approximation at small *df*.

---

## Proposed PR Breakdown by Wave

### Phase 0 — Graduate the Spec & Prune Backlog (1 docs PR)

- **`docs/statistical-philosophy.md`:** Remove the top *"do not reference"* draft banner and promote it to CurveBook's adopted statistical specification; rebase onto `main` so links to [`figure-design.md`](figure-design.md) resolve cleanly.
- **`AGENTS.md`:** Add `docs/statistical-philosophy.md` to *Before You Start — Read by Task*.
- **`docs/statistical-philosophy-sources.md` & `docs/ROADMAP.md`:** Triage unplaced `Ideas reported` rows (promote approved items to `ROADMAP.md` / `figure-design.md` / `interface-design.md` and decline the rest) so `sources.md` remains a clean citation ledger and decision log.

---

### Wave 1 — Honesty, Wording & Missing Uncertainty (6 scoped PRs; no schema migration)

*Compatibility note:* Stored result tabs on reopened `.curvebook` projects stay untouched and no stored numbers or executed methods change; newly calculated or recalculated sheets gain additive CIs, captions, and details notes.

#### PR 1.1: Assumption Checklist Honesty (`SPD3`, `SPD5` — `SP3.3`, `SP3.4`, `SP7.3`)
- **`crates/doc/src/result/mod.rs`:** Clarify `ChecklistStatus::Pass` vs. `ChecklistStatus::Info`; use `ChecklistStatus::Info` (`"No violation detected"`) for non-rejecting normality and variance checks so the UI never displays a green `Pass` badge implying normality or equal variance is proven.
- **`crates/stats/src/two_group/sheet.rs` & `crates/stats/src/regression.rs`:** Replace `ChecklistStatus::Pass` on non-rejecting normality/variance checks with `ChecklistStatus::Info`. Remove the `ChecklistStatus::Violated` variance-pretest gate on Student's *t* (`SPD5`); report factual spread summaries and state the concrete statistical consequence for *this* result (`SP3.3`) without naming a replacement test.

#### PR 1.2: Missing Effect-Size Confidence Intervals & Label Audit (`SPD7` — `SP1.1`, `SP1.2`, `SP1.3`)
- **`crates/stats/src/two_group/` & `crates/stats/src/anova/`:** Add exact noncentral-*t* CI for paired Cohen's *d*<sub>z</sub> and exact noncentral-*F* (Steiger, 2004) CIs for one-way ANOVA $\omega^2$ and Cohen's *f*, with pinned R/Python `D1` oracle cases in `crates/stats/tests/stats_suite/`.
- **Label audit (`crates/stats`, `crates/engine/src/methods_report/`):** Verify explicit standardiser subscripts, Hedges' *g* preference at *n* < 20, zero bare `"±"`/`"error"` strings, and zero `"small"/"medium"/"large"` labels.

#### PR 1.3: Compact Letter Display Explanations (`SPD6` — `SP7.4`)
- **`crates/chart/src/column_grouped/brackets_cld.rs` & `crates/engine/src/methods_report/`:** Emit a generated caption/legend/methods-report sentence whenever a compact letter display is active: *"Means sharing at least one letter are not significantly different by `<test>` at α = `<alpha>`."* (Piepho, 2018).
- **`docs/reference/glossary.md`:** Update the CLD definition to match `SP7.4`.

#### PR 1.4: Power Studio Label & Planning-Only Wording (`SPD8` — `SP11.1`)
- **`crates/stats/src/power.rs` & `crates/ui-egui/src/egui_shell/power_studio.rs`:** Rename `"Achieved power"` (next to `"Power at continuous N"`) to plain wording referencing the rounded sample size—e.g. `"Power at n = 24"` dynamically (or `"Power at n₁ = …, n₂ = …"` / `"Power at N = …"` for unequal/total designs)—and add a one-line planning-only note pointing finished studies to confidence intervals or equivalence tests.

#### PR 1.5: Uncheckable Assumptions, Small-*n* Details & Unreachable $\alpha$ (`SPD2` — `SP7.5`, `SP8.2`, `SP8.3`, decisions 9, 11)
- **`crates/stats/src/` & `crates/engine/src/methods_report/`:**
  - Add an informational `Uncheckable assumptions` block to the details drawer (`Assumptions` tab) and methods report (never a result-sheet banner, per `SP10`): experimental-unit independence (Lazic et al., 2018), representative sampling, replicate level, paired-median/Hodges–Lehmann symmetry labels, reference-distribution approximations (`SP8.2`), and survival follow-up extent / non-informative censoring (Pocock et al., 2002).
  - Add one combined details-drawer line when any group has `n <= 5` independent observations covering imprecise variance/uncertainty, skew sensitivity of approximate *P* values (including Welch's), and small-sample exaggeration (`SP7.5`), without switching methods.
  - On exact rank tests, emit a factual note when the smallest attainable *P* value (after multiplicity correction) exceeds $\alpha$.

#### PR 1.6: Copy-Only Curve-Fitting Honesty & Initial `SP10` Quietness Pass (`SP6.2`, `SP6.5`, `SP6.6`, `SP10`)
- **`crates/engine/src/methods_report/describe_regression.rs`:** Audit AICc wording so `"significant"` and `"reject"` never appear (reporting $\Delta\text{AIC}_c$, Akaike weights, and evidence ratios); ensure fixed parameters (*a priori*) are reported separately from box-constrained bounds (`SP6.2`).
- **`crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` & i18n strings:** Ensure all linearising transform presets (Lineweaver–Burk, Eadie–Hofstee, Hanes–Woolf, Scatchard) carry clear **display-only** labelling (`SPA22`).
- **`crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs` & `trailing_studio/results_interpret.rs`:** Initial `SP10` quietness pass confirming routine caveats stay out of result-sheet banners and messages stay one-sentence, dismissible, non-blocking, and non-lecturing.

---

### Wave 2a — Schema v13 Reproducibility Guard (1 isolated PR)

#### PR 2a.1: Schema v13 Backward-Reproducibility Guard (`SP4.3`, `SP8.1`, decision 15)
- **`crates/doc/src/error.rs`, `crates/doc/src/schema.rs`, migration path:** Bump `CURRENT_SCHEMA_VERSION` from `12` to `13`. On load of `schema_version <= 12`, explicitly populate `OrdinaryAnova`, `MultiplicityMethod::None`, `ErrorBarMetric::Sd`, `TwoGroupMethod::UnpairedT`, and legacy data-derived RMST $\tau$ provenance wherever omitted. Remove `skip_serializing_if = "is_default"` on statistical method, multiplicity, error-bar, and resampling-seed fields so v13+ files record the executed specification explicitly.
- **Verification:** Separately verify (1) **reopening** legacy fixtures preserves exact stored results and executed methods across versions, and (2) **rerunning** unchanged analyses reproduces identical outputs on the same platform within a release (and within documented tolerance across platforms). Regenerate JSON schemas.

---

### Wave 2b — New-Analysis Defaults, Precision & Ratios (6 scoped PRs; depends on Wave 2a)

#### PR 2b.1: Welch's *t* & Welch-Only ANOVA Defaults (`SPD14` — `SP4.2`, `SP10.4`, decisions 1, 11, 14)
- **`crates/doc/src/analysis/biostats_anova.rs`, `crates/stats/src/anova/`, `crates/ui-egui`:** Add `OneWayMethod::WelchAnova` as the single primary omnibus default for new analyses; set new-analysis defaults to `TwoGroupMethod::WelchT` and `OneWayMethod::WelchAnova`, keeping `BrownForsytheAndWelch` for saved projects and explicit sensitivity comparisons naming a primary test. Label `UnpairedT` and `OrdinaryAnova` as assuming equal variances and add a `"Why this default?"` disclosure with a copyable reviewer sentence (`SP10.4`).

#### PR 2b.2: Post-Hoc FWER Multiplicity Defaults (`SPD15` — `SP8.4`, `SP8.6`, decisions 6, 12)
- **`crates/doc/src/analysis/multiplicity.rs`, `crates/ui-egui`, `crates/stats/src/anova/`:** Default new post-hoc follow-up families to `GamesHowell` (Welch ANOVA, noting approximate control at small unequal *n*; Games & Howell, 1976), `TukeyHsd` all-pairs / `Dunnett` vs-control (ordinary ANOVA), and `HolmBonferroni` (general families), keeping FDR default on screening analyses and user-supplied *P*-value stacks. Keep `None` (stating expected false positives under the universal null) and `BenjaminiHochbergFdr` (*q* values) one choice away, always reporting every comparison in the family (`SP8.6`).

#### PR 2b.3: Group Graph Default Error Bar (`SPD13` — `SP2.2`, decisions 8, 9)
- **`crates/doc/src/graph.rs`, `crates/chart/src/column_grouped/`, `docs/figure-design.md`:** Change new-graph default in `default_gdo_for_archetype` from `ErrorBarMetric::Sd` to `ErrorBarMetric::ConfidenceInterval95` overlaid on individual points. For the **default** new-graph view only (never overriding explicit user-selected bars or altering saved figures), render individual points + mean/median mark with no error bar when `n <= 3`. Update `figure-design.md` `F4.1` and chart-suite golden tests.

#### PR 2b.4: Explicit Equivalence Bounds & Explicit RMST Horizon (`SPD9` — `SP1.7`, `SP3.2`, `SP3.5`)
- **`crates/doc/src/analysis/biostats.rs`, `crates/ui-egui`, `crates/stats/src/two_group/`:** Add `reason: Option<String>` to `EquivalenceSpec` (carried into results and methods reports); remove the silent `±0.5` prefill when enabling TOST in the UI dialog and require explicit user-entered bounds (no stock `d = 0.2/0.5/0.8` presets).
- **`crates/doc/src/analysis/biostats_anova.rs`, `crates/stats/src/survival.rs`, `crates/ui-egui`:** Pair hazard ratios prominently with median survival + CI (`SP1.7`). For **new** analyses with `compute_rmst = true`, require an explicit user-supplied `rmst_horizon` $\tau$ instead of silently deriving $\tau$ from observed follow-up (`tau_is_default`); keep saved projects' derived $\tau$ intact and clearly labelled as data-derived.

#### PR 2b.5: SE-Driven Display Rounding & `I6.10` Replacement (`SPD1` — `SP1.6`, decision 7)
- **`docs/interface-design.md` (`I6.10`), `crates/ui-egui`, & `crates/engine` formatters:** **Replace** [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10`'s current four-decimal *P*-value default with the adaptive schedule (`≥ 0.10` → 2 decimals, `[0.001, 0.10)` → 3 decimals, `[0.0001, 0.001)` → 4 decimals, `< 0.0001` below `0.0001`; alternate formats selectable). Implement SE-driven estimate rounding (2 significant digits on SE, CI aligned to estimate decimals, fallback 3 significant digits). Preserve full `f64` precision in stored values, raw copy, and exports.

#### PR 2b.6: Fold-Change Ratio Framing (`SPD16` — `SP1.3`)
- **`crates/stats/src/two_group/`, `crates/stats/src/anova/`, `crates/engine/src/methods_report/`:** Surface fold-change ratios with back-transformed asymmetric CIs as the leading effect on positive log-scale group comparisons.

---

### Wave 3 — Design Provenance, Unit Integrity & Blocked Runs (5 scoped PRs)

#### PR 3.1: Optional Study Intent, Experimental Unit & Target Estimand (`SPD11` — `SP8.1`, `SP8.5`, `SP10.4`, decision 10)
- **`crates/doc/src/analysis.rs`, `crates/engine`, `crates/ui-egui`:** Add optional `study_intent: Option<StudyIntent>` (`PreSpecified` / `Exploratory`), `experimental_unit: Option<String>`, and `target_estimand: Option<String>` on `AnalysisSpec` (unset by default, non-blocking, remembered and editable). Flow all three into results and methods reports, stating `"unspecified"` when unit/estimand are omitted and labelling exploratory *P* values as exploratory without hiding exact values.

#### PR 3.2: Pre-Specified vs. Data-Driven ROC Cutpoints (`SPD12` — `SP3.2`, `SPA26`)
- **`crates/doc/src/analysis/`, `crates/stats/src/roc.rs`, `crates/ui-egui`:** Add an optional pre-specified cutpoint input to ROC analysis (reporting sensitivity, specificity, PPV, NPV, LR+ with CIs at that threshold). Label every data-selected threshold (including max Youden's *J*) as data-driven/exploratory regardless of sample size, and add a details-drawer optimism-bias note when `min(n_cases, n_controls) ≤ 50`.

#### PR 3.3: Nested-Table Unit Guardrails & Generated Unit-Count Legend Line (`R24.8` — `SP2.3`, `SPA6`, `SPA7`)
- **`crates/chart/src/column_grouped/mod.rs`, `crates/chart/src/scales/`:** Execute `R24.8` (no inferential SEM/CI bars from technical replicates at *n* = 1 unit; no silent mixing of unit-level and replicate-level box/violin distributions on the same axis).
- **Legend/caption generation (`crates/chart`, `crates/engine/src/methods_report/`):** Emit a concise unit-count legend line for nested and multi-run figures (e.g. `"n = 4 mice; points are wells; bars show 95% CI of unit means"`, using the named experimental unit when supplied; Lord et al., 2020, p. 4).

#### PR 3.4: Independent-Run Blocked Workflow & Serial Individual Trajectories (`SP2.4`, `SP3.1`, `SP3.6`, `SP3.7`, decision 13)
- **`crates/stats/src/anova/`, `crates/engine`, `crates/chart`, `crates/ui-egui`:** Operationalise `SP3.6` / `SP3.7` (crossed runs with technical wells → one summary per run × condition blocked by run, displaying individual run contrasts beside the pooled estimate + CI; independently assigned units within runs → retain units and block by run; nested designs → unit summaries or REML + Kenward–Roger with explicit singularity/unreliability flags and no auto-simplification). Surface individual-trajectory ("spaghetti" / small-multiples) plotting for serial measurements on the same subjects (`SP2.4`).

#### PR 3.5: Control-Normalisation Note, Exclusion-Reason Completeness & Final `SP10` Audit (`SP5.1`–`SP5.3`, `SP10`, `SPA18`)
- **`crates/engine/src/methods_report/` & `crates/ui-egui/src/`:** Ensure methods reports list per-group exclusion reasons (or state there were none) separately from missing counts and record normalisation denominators. Add the single quiet, dismissible note when a one-sample test against 100 % runs on control-normalised data (`SPA18`), and complete the final `SP10` banner/tooltip sweep.

---

### Wave 4 — Curve Fitting & Dose–Response Depth (`SP6`; waits for curve fitting to unpin)

*Note: Clauses depending on provisional `SP6.5`/`SP6.6` passages wait on primary-source/printed-text verification before enforcing hard behavioural locks.*

#### PR 4.1: ROUT All-Points Comparison Fit (`SPD4` — `SP5.4`, decision 3)
- **`crates/fit/src/result.rs`, `crates/fit/src/solver/`, `crates/ui-egui`:** Whenever `OutlierHandling::Eliminate` removes ≥ 1 point, attach the all-points least-squares comparison fit (one click away in the result sheet) and report the observed change in key parameter estimates and CIs in the methods report, labelling the filtered fit post-selection.

#### PR 4.2: Parameter Uncertainty in Pure Robust Mode (`SPD10` — `SP6.8`)
- **`crates/fit/src/result.rs`, `crates/fit/src/diagnostics.rs`:** Replace `NotApplicableInRobustMode` for parameter SEs/CIs on `FitMethod::RobustCauchy` with the chosen uncertainty estimator (**open design call:** analytic information-type / sandwich covariance per Ritz et al., 2015, p. 7 vs. fixed-dose residual bootstrap with `r ≥ 10,000` and recorded seed per Hesterberg, 2015, §§3.6, 5.1), while keeping model-comparison *F*/LRT/AICc disabled in robust mode (verified `SP6.6` clause; Motulsky & Brown, 2006).

#### PR 4.3: Dose–Response Numerical Guardrails (`SP6.1`–`SP6.7`)
- **`crates/fit/src/result.rs`, `crates/fit/src/models/pharma.rs`:** Audit and test exact `X = 0` handling on linear-X 4PL/5PL models (`SPA21`, no silent fudge constant); add Sebaugh (2011) bend-point plateau diagnostic notice alongside `append_midpoint_extrapolation_checks` (`R13.1`, `SPA24`); verify relative vs. absolute EC50/IC50, 5PL location *c* vs. EC50, and pairing of $R^2$ with $s_{y\cdot x}$, residual plots, runs test, and `|r| > 0.99` correlation flags.

#### PR 4.4: Direct Curve Parameter Contrasts & Two-Stage Independent-Run Curves (`R26.16`, `R26.17`)
- **`crates/fit`, `crates/engine`, `crates/ui-egui`:** Implement `R26.16` (joint-fit parameter contrasts with profile-likelihood CIs and FWER-controlled pairwise contrasts for 3+ curves) and `R26.17` (fit one curve per independent experiment → extract `LogEC50`/`Emax`/`HillSlope` into a linked Column or Paired/Blocked comparison with geometric means and fold-change ratios, flagging `Ambiguous` curves). Split into two PRs (one per roadmap ID) at execution time.

---

### Wave 5 — Fast-Follow Capabilities (2 independent PRs)

#### PR 5.1: One-Click Sensitivity Comparison (`R26.12` — `SP5.4`, decision 4)
- **`crates/engine`, `crates/ui-egui`:** Ship ephemeral read-only side-by-side comparison view covering narrow pairs (with vs. without exclusions; parametric vs. nonparametric explicitly labelled as different estimands; OLS vs. $1/Y^2$ vs. robust Cauchy) with typed partial-failure handling.

#### PR 5.2: Type S Error & Exaggeration Ratio in Power Studio (`R26.15` — `SP11.1`)
- **`crates/stats/src/power.rs`, `crates/doc`, `crates/chart`, `crates/ui-egui`:** Add deterministic shifted central-*t* Type S error rate and exaggeration ratio (with companion curve and external-effect input) for *t*-test families and linear-regression slope. Validate against Gelman & Carlin's normal-limit cases and an independent `scipy` numerical-integration oracle for finite *df*, and explicitly document/surface its relationship to Power Studio's existing exact noncentral-*t* power at small *df*.

---

## Verification Plan

- **Scoped numerical & domain suites:**
  - `cargo test --locked -p curvebook-doc`
  - `cargo test --locked -p curvebook-stats --test stats_suite`
  - `cargo test --locked -p curvebook-fit --test fit_suite`
  - `cargo test --locked -p curvebook-chart --test chart_suite`
- **Behavioural output checks vs. static repo gates ([`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)):**
  - Runtime checks (non-rejecting assumption tests emit `ChecklistStatus::Info`, zero `"small/medium/large"` effect labels in `ResultSheet`, zero `"significant"` in AICc methods-report prose) are tested behaviourally in `stats_suite` / `fit_suite` by running real analyses.
  - Any static repository-file text scan belongs in an existing `cargo xtask` gate (`brands`, `policy`, `citations`, or `docs-site`)—never in a crate test suite and never as a new `xtask` subcommand without maintainer approval (`AGENTS.md §3`).
- **Workspace gates:** `cargo xtask ci quick --transitive`, `cargo xtask brands`, `cargo xtask citations`, `cargo xtask workflows`.
- **Migration & reproducibility fixtures (Wave 2a):** Load `schema_version <= 12` fixture `.curvebook` files and assert identical reopened stored methods, error bars, RMST-$\tau$ labels, and numeric outputs after upgrading to `schema_version = 13`; rerun unchanged v13+ analyses (including fixed-seed resampling) on the same platform within a release and assert identical output (within documented tolerance across platforms).
- **UI verification:** Five-stage `WorkflowRun` GUI tests plus `ui_screenshot` + `ui_inspect` (AccessKit) on every UI PR per [`AGENTS.md §3`](../AGENTS.md#3-working-defaults-should) and [`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes).
