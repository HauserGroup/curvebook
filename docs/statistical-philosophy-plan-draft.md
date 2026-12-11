# Implementation Plan: Adopting CurveBook's Statistical Philosophy (`SP1`–`SP11`) (draft)

> **Draft implementation plan.** Captures the phased execution strategy for adopting [`statistical-philosophy.md`](statistical-philosophy.md) (`SP1`–`SP11`, `SPA1`–`SPA28`, `SPD1`–`SPD16`, and decisions 1–15 in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md)). Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).

## Goal Description

Adopt and implement the consolidated Statistical Philosophy across CurveBook's documentation, document schema, statistical engine, curve-fitting engine, charting, and desktop UI.

The work is structured into **five phases (Phases 0–4)** decomposed into small, independently reviewable PRs (one roadmap item / concern per PR, per `AGENTS.md §3`). Every default change separates **reopening** saved `.curvebook` output from **rerunning** unchanged analyses (`SP4.3`, `SP8.1`, [`file-formats.md`](file-formats.md)).

```mermaid
flowchart LR
    P0["Phase 0: Graduate Spec & Prune Backlog (1 PR)"]
    P1["Phase 1: Wording, Honesty & Missing CIs (5 PRs)"]
    P2A["Phase 2a: Schema v13 Guard & Legacy Migration (1 PR)"]
    P2B["Phase 2b: New-Analysis Defaults (4 PRs)"]
    P3["Phase 3: Curve Fitting & Dose–Response SP6 (3 PRs)"]
    P4["Phase 4: Rounding, Tags, Design Analysis & SP10 Sweep (5 PRs)"]

    P0 --> P1
    P0 --> P2A
    P2A --> P2B
    P0 --> P3
    P1 --> P4
    P2B --> P4
    P3 --> P4
```

---

## Key Architectural Constraints & Open Decisions

- **Schema & backward-reproducibility guard (Phase 2a):** Several persisted enums (`OneWayMethod`, `MultiplicityMethod`, `ErrorBarMetric`) currently use `#[default]` with `#[serde(default, skip_serializing_if = "is_default")]`. Changing `#[default]` in place would silently alter reloaded legacy `.curvebook` files—violating `SP4.3` and [`file-formats.md`](file-formats.md). Strategy: bump `CURRENT_SCHEMA_VERSION` (`12` → `13`), materialise explicit legacy values (`OrdinaryAnova`, `MultiplicityMethod::None`, `ErrorBarMetric::Sd`, `UnpairedT`) when migrating `schema_version <= 12`, and always serialise the chosen method and any resampling seed explicitly in v13+. Keep the two `SP8.1` promises distinct: **reopening** always displays exact stored results across versions; **rerunning** reproduces identical outputs deterministically within a release (and documents version/algorithm boundaries across releases). New-analysis defaults live in dedicated `default_for_new_analysis()` constructors and UI dialog initialisers.
- **Resolved decision 1 (`SP4.2`; [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md) decision 14) — Welch-only ANOVA:** Add a dedicated `OneWayMethod::WelchAnova` as the single primary omnibus default for new analyses (Delacre et al., 2019), keeping `BrownForsytheAndWelch` for saved projects and explicit sensitivity comparisons (naming the primary test).
- **Open decision 2 — `Ideas reported` triage:** Promote/decline the unplaced rows in [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) during Phase 0, or keep the table intact and promote items lazily as they are scheduled.
- **Open decision 3 — Starting order after Phase 0:** Start with Phase 1 (zero-breaking honesty/wording/CI fixes) or jump straight to Phase 3 (curve fitting `SP6` / `SPD4` / `SPD10` / Sebaugh bend points).

---

## Proposed Changes

### Phase 0 — Graduate the Spec & Prune Backlog (1 docs PR)

- **`docs/statistical-philosophy.md`:** Remove the top *"do not reference"* draft banner and promote it to CurveBook's adopted statistical specification; rebase onto `main` so links to [`figure-design.md`](figure-design.md) resolve cleanly.
- **`AGENTS.md`:** Add `docs/statistical-philosophy.md` to *Before You Start — Read by Task*.
- **`docs/statistical-philosophy-sources.md` & `docs/ROADMAP.md`:** Triage the unplaced `Ideas reported` rows (promote approved items to `ROADMAP.md` / `figure-design.md` / `interface-design.md` and decline the rest) so `sources.md` remains a clean citation ledger and decision log.

---

### Phase 1 — Zero-Breaking Wording, Honesty & Missing CIs (5 scoped PRs)

#### PR 1.1: Assumption Checklist Honesty (`SPD3`, `SPD5` — `SP3.3`, `SP3.4`, `SP7.3`)
- **`crates/doc/src/result/mod.rs`:** Clarify `ChecklistStatus::Pass` vs. `ChecklistStatus::Info`; use `ChecklistStatus::Info` (`"No violation detected"`) for non-rejecting normality and variance checks so the UI never displays a green `Pass` badge implying normality is proven.
- **`crates/stats/src/two_group/sheet.rs` & `crates/stats/src/regression.rs`:** Replace `ChecklistStatus::Pass` on non-rejecting normality/variance checks with `ChecklistStatus::Info`. Remove the `ChecklistStatus::Violated` variance-pretest gate on Student's *t* (`SPD5`); report factual spread summaries and state the concrete statistical consequence for *this* result (`SP3.3`) without naming a replacement test.

#### PR 1.2: Compact Letter Display Explanations (`SPD6` — `SP7.4`)
- **`crates/chart/src/column_grouped/brackets_cld.rs` & methods-report generator (`crates/stats`):** Emit a generated caption/legend/methods-report sentence whenever a compact letter display is active: *"Means sharing at least one letter are not significantly different by `<test>` at α = `<alpha>`."* (Piepho, 2018; scoped under §4 to defining test-derived displays rather than declaring scientific conclusions).
- **`docs/reference/glossary.md`:** Update the CLD definition to match `SP7.4`.

#### PR 1.3: Power Tool Label & Planning-Only Wording (`SPD8` — `SP11.1`)
- **`crates/stats/src/power.rs` & `crates/ui-egui` power wizard:** Rename `"Achieved power"` → `"Actual power (rounded N)"` and add a one-line planning-only note pointing finished studies to confidence intervals or equivalence tests.

#### PR 1.4: Missing Effect-Size Confidence Intervals (`SPD7` — `SP1.1`)
- **`crates/stats/src/two_group/` & `crates/stats/src/anova/`:** Add exact noncentral-*t* CI for paired Cohen's *d*<sub>z</sub> and exact noncentral-*F* (Steiger, 2004) CIs for one-way ANOVA ω² and Cohen's *f*, with pinned R/Python `D1` oracle cases in `crates/stats/tests/stats_suite/`.

#### PR 1.5: Uncheckable Assumptions in Details & Methods Report (`SPD2` — `SP8.3`)
- **`crates/stats/src/` (methods report & details checklist builders):** Add an informational `Uncheckable assumptions` block to the details drawer and methods report (never as a result-sheet banner, per `SP10`): experimental-unit independence (Lazic et al., 2018), representative sampling, and replicate level.

---

### Phase 2 — Schema v13 Guard & New-Analysis Defaults (5 scoped PRs)

#### PR 2.1: Schema v13 Backward-Reproducibility Guard (`SP4.3`, `SP8.1`, decision 15)
- **`crates/doc/src/error.rs`, `crates/doc/src/schema.rs`, migration path:** Bump `CURRENT_SCHEMA_VERSION` from `12` to `13`. On load of `schema_version <= 12`, explicitly populate `OrdinaryAnova`, `MultiplicityMethod::None`, `ErrorBarMetric::Sd`, and `TwoGroupMethod::UnpairedT` wherever omitted. Remove `skip_serializing_if = "is_default"` on statistical method, multiplicity, error-bar, and resampling-seed fields so v13+ files record the executed specification explicitly. Verify both `SP8.1` boundaries separately: **reopening** preserves exact stored results across versions, and **rerunning** reproduces identical outputs deterministically within a release. Regenerate JSON schemas.

#### PR 2.2: Welch's *t* & Welch's ANOVA Defaults (`SPD14` — `SP4.2`, decisions 1, 11, 14)
- **`crates/doc/src/analysis/biostats_anova.rs`, `crates/stats/src/anova/`, `crates/ui-egui`:** Add `OneWayMethod::WelchAnova` as the single primary omnibus default for new analyses (decision 14) and set new-analysis defaults to `TwoGroupMethod::WelchT` and `OneWayMethod::WelchAnova`, keeping `BrownForsytheAndWelch` for saved projects and explicit sensitivity comparison (naming the primary test). Label `UnpairedT` and `OrdinaryAnova` as assuming equal variances; add a `"Why this default?"` popover with a reviewer-ready sentence (`SP10`), and wire the shared *n* ≤ 5 details-drawer note (`SP7.5`, PR 4.2) covering variance imprecision, skew sensitivity, and small-sample exaggeration without switching methods.

#### PR 2.3: Post-Hoc FWER Multiplicity Defaults (`SPD15` — `SP8.4`, decisions 6, 12)
- **`crates/doc/src/analysis/multiplicity.rs`, `crates/ui-egui`, `crates/stats/src/anova/`:** Default new post-hoc families to `GamesHowell` (Welch ANOVA, labelled as approximate FWER control, especially at *n* < 6; Games & Howell, 1976), `TukeyHsd` all-pairs / `Dunnett` vs-control (ordinary ANOVA), and `HolmBonferroni` (general families), keeping `None` (labelled + expected false positives) and `BenjaminiHochbergFdr` (*q* values) one choice away and carrying the stated FWER rationale (decision 12; Bender & Lange, 2001).

#### PR 2.4: Group Graph Default Error Bar (`SPD13` — `SP2.2`, decisions 8, 9)
- **`crates/doc/src/graph.rs`, `crates/chart/src/column_grouped/`, `docs/figure-design.md`:** Change new-graph default in `default_gdo_for_archetype` from `ErrorBarMetric::Sd` to `ErrorBarMetric::ConfidenceInterval95` overlaid on individual points. For the **default** new-graph view only (never overriding explicit user-selected bars or altering saved figures), render individual points + mean/median mark with no error bar when a group has `n <= 3` (presentation threshold). Update `figure-design.md` `F4.1` and chart-suite golden tests.

#### PR 2.5: Explicit Equivalence Bounds (`SPD9` — `SP3.5`)
- **`crates/doc/src/analysis/biostats.rs`, `crates/ui-egui`, `crates/stats/src/two_group/`:** Add `reason: Option<String>` to `EquivalenceSpec` (carried into results and methods reports). Remove the silent `±0.5` prefill when enabling TOST in the UI dialog; require explicit user entry for lower and upper bounds (no stock `d = 0.2/0.5/0.8` presets).

---

### Phase 3 — Curve Fitting & Dose–Response (`SP6`, 3 scoped PRs)

#### PR 3.1: ROUT All-Points Comparison Fit (`SPD4` — `SP5.4`)
- **`crates/fit/src/result.rs`, `crates/fit/src/solver/`, `crates/ui-egui`:** Whenever `OutlierHandling::Eliminate` removes ≥ 1 point, attach the all-points least-squares comparison fit (one click away in the result sheet) and report the **observed change in key parameter estimates and CIs** in the methods report (leaving whether the shift is scientifically important to the user, and noting that the filtered fit still follows data-dependent selection).

#### PR 3.2: Parameter Uncertainty in Pure Robust Mode (`SPD10` — `SP6.8`)
- **`crates/fit/src/result.rs`, `crates/fit/src/diagnostics.rs`:** Compute residual-bootstrap or information-type sandwich CIs for `FitMethod::RobustCauchy` instead of emitting `NotApplicableInRobustMode` for parameter uncertainty (keeping model-comparison *F*/LRT/AICc disabled in robust mode per Motulsky & Brown, 2006, `SP6.6`). If using bootstrap CIs on designed dose–response curves, match the resampling scheme to the fixed-dose design—resampling residuals (or conditional on dose under heteroscedasticity) with `r ≥ 10,000` resamples rather than resampling `(X, Y)` pairs, which can drop rare dose levels (Hesterberg, 2015, §§3.6, 5.1).

#### PR 3.3: Dose–Response Diagnostics & Cleanliness (`SP6.1`, `SP6.3`, `SP6.5`, `SP6.6`, `SP6.7`)
- **`crates/fit/src/result.rs`, `crates/fit/src/models/pharma.rs`, `crates/stats`:** Audit and test exact `X = 0` handling on linear-X 4PL/5PL models (`SPA21`, no arbitrary fudge constant). Add Sebaugh (2011) bend-point plateau diagnostic notice alongside `append_midpoint_extrapolation_checks` (`R13.1`, `SPA24`). Audit AICc wording (no `"significant"` / `"reject"`) and label Lineweaver–Burk output as display-only (`SPA22`, `SPA23`).

---

### Phase 4 — Cross-Cutting Features & `SP10` Quietness Pass (5 scoped PRs)

#### PR 4.1: SE-Driven Display Rounding & `I6.10` Update (`SPD1` — `SP1.6`, decision 7)
- **`docs/interface-design.md` (`I6.10`), `crates/ui-egui`, & `crates/engine` formatters:** Update [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10` (currently fixed four-decimal *P* values by default) and the display formatters together: round displayed estimates to match 2 significant digits of their SE, align CI decimals to the estimate (fallback 3 sig digits), and format default *P* values to 2 decimals at `≥ 0.10`, 3 decimals in `[0.001, 0.10)`, 4 decimals in `[0.0001, 0.001)`, and `< 0.0001` below `0.0001` (keeping alternate display formats selectable). Preserve full `f64` precision in stored values, raw copy, and exports.

#### PR 4.2: Combined Small-Sample Details Note & Unreachable α (`SP7.5` — decisions 9, 11)
- **`crates/stats/src/`:** Add one combined details-drawer line when any group has `n <= 5` independent observations covering imprecise variance/uncertainty, skew sensitivity of approximate *P* values (including Welch's), and small-sample exaggeration (`SP10`), and emit a factual note on exact rank tests when the smallest attainable *P* value (after multiplicity correction) exceeds α.

#### PR 4.3: Optional Study Intent, Experimental Unit/Estimand, ROC Cutpoint & Fold-Change Ratios (`SPD11`, `SPD12`, `SPD16` — `SP1.3`, `SP3.2`, `SP8.1`, `SP8.5`)
- **`crates/doc/src/analysis.rs`, `crates/stats/src/roc.rs`, `crates/engine`, `crates/ui-egui`:** Add optional `study_intent: Option<StudyIntent>` (`PreSpecified` / `Exploratory`), `experimental_unit: Option<String>`, and `target_estimand: Option<String>` on `AnalysisSpec`, flowed into results and methods reports (stating when the unit was not specified rather than assuming one, `SPD11`; exploratory work still shows exact *P* values, clearly labelled). Add an optional pre-specified cutpoint input to ROC analysis; label every data-selected threshold (including max Youden's *J*) as data-driven/exploratory regardless of sample size (`SP3.2`), and add an extra optimism-bias note in the details drawer when `min(n_cases, n_controls) <= 50` (`SPD12`). Surface fold changes with back-transformed asymmetric intervals on log-scale ratio comparisons (`SPD16`).

#### PR 4.4: Existing Scoped Roadmap Items (`R24.8`, `R26.12`, `R26.15`)
- Execute `R24.8` (nested-table *n* = 1 warning), `R26.12` (one-click sensitivity comparison), and `R26.15` (Type S error and exaggeration ratio in power tool) on their own branches.

#### PR 4.5: Final `SP10` Quietness & UX Audit
- **`crates/ui-egui/src/`:** Sweep all result-sheet banners/warnings to enforce `SP10` (actionable only, one plain non-blocking dismissible sentence, no lecturing, no exclamation marks), and add the one-sentence control-normalisation note (`SPA18`) when a one-sample test against 100 % runs on control-normalized data.

---

## Verification Plan

- **Scoped suites:** `cargo test --locked -p curvebook-doc`, `-p curvebook-stats --test stats_suite`, `-p curvebook-fit --test fit_suite`, `-p curvebook-chart --test chart_suite`.
- **Workspace gates:** `cargo xtask ci quick --transitive`, `cargo xtask brands`, `cargo xtask citations`, `cargo xtask workflows`.
- **Migration & reproducibility tests (Phase 2a):** Verify both `SP8.1` boundaries separately—(1) load `schema_version <= 12` fixture `.curvebook` files and assert identical reopened stored methods, error bars, and numeric outputs after upgrading to `schema_version = 13`; (2) rerun unchanged analyses (including fixed-seed resampling) within the same release and assert deterministic output.
- **UI verification:** Five-stage `WorkflowRun` GUI tests plus `ui_screenshot` + `ui_inspect` (AccessKit) on each UI PR per `AGENTS.md §3` and [`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes).
