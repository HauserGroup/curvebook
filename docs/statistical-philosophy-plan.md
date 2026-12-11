# Implementation Plan: Adopting CurveBook's Statistical Philosophy (draft)

> **Draft engineering plan.** PR slices, crate touchpoints, migrations, and tests for the features in [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md), under the same wave names. What each feature does for users is described there and the requirements in [`statistical-philosophy.md`](statistical-philosophy.md); this file does not restate them. Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).

One concern per PR ([`AGENTS.md §3`](../AGENTS.md#3-working-defaults-should)). Every default change keeps **reopening** (stored results unchanged across versions) separate from **rerunning** (identical output on the same platform within a release, within documented tolerance across platforms; decision 15).

---

## Phase 0 — Adoption & backlog (docs only)

- **Only if the maintainer adopts the spec:** lift the banner on `docs/statistical-philosophy.md` and list it in `AGENTS.md` *Before You Start*.
- Triage the remaining *Open* rows of the ideas table in `docs/statistical-philosophy-sources.md`.

---

## Wave 1 — No schema change (6 PRs)

Reopened projects keep their stored result tabs; recalculated sheets gain the additions.

- **PR 1.1 Assumption checks (`SPD3`, `SPD5`).** `crates/doc/src/result/mod.rs`, `crates/stats/src/two_group/sheet.rs`, `crates/stats/src/regression.rs`: emit `ChecklistStatus::Info` ("No violation detected") for non-rejecting normality and variance checks; drop the `Violated` variance gate on Student's *t*.
- **PR 1.2 Effect-size CIs (`SPD7`).** `crates/stats/src/two_group/`, `crates/stats/src/anova/`: exact noncentral-*t* CI for paired *d*<sub>z</sub>; exact noncentral-*F* CIs for ω² and Cohen's *f* (record the source in the sources file before implementing). Pinned `D1` oracle cases in `stats_suite`. Label audit in `crates/stats` and `crates/engine/src/methods_report/`.
- **PR 1.3 Letter displays (`SPD6`).** `crates/chart/src/column_grouped/brackets_cld.rs`, `crates/engine/src/methods_report/`, `docs/reference/glossary.md`: generated caption and methods sentence.
- **PR 1.4 Power label (`SPD8`).** `crates/stats/src/power.rs`, `crates/ui-egui/src/egui_shell/power_studio.rs`: "Power at *n* = …" (or *n*₁/*n*₂, *N*) and a planning-only note.
- **PR 1.5 Details-drawer notes (`SPD2`, `SP7.5`, `SP8.2`).** `crates/stats/src/`, `crates/engine/src/methods_report/`: uncheckable-assumptions block, the *n* ≤ 5 note, and the unreachable-α note on exact rank tests.
- **PR 1.6 Fixed parameters and quietness pass (`SP6.2`, `SP10`).** `crates/engine/src/methods_report/describe_regression.rs`: report fixed parameters separately from bounds. `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs`, `trailing_studio/results_interpret.rs`: initial `SP10` pass.

---

## Wave 2a — Reproducibility guard (1 PR)

- **PR 2a.1 Schema v13 (`SP4.3`, `SP8.1`).** `crates/doc/src/schema.rs`, `crates/doc/src/error.rs`, migration path. Bump `CURRENT_SCHEMA_VERSION` 12 → 13. On loading `schema_version <= 12`, write out the legacy values that today come from `#[default]` (`OrdinaryAnova`, `MultiplicityMethod::None`, `ErrorBarMetric::Sd`, `TwoGroupMethod::UnpairedT`) and mark any data-derived RMST horizon as such. Drop `skip_serializing_if = "is_default"` on method, multiplicity, error-bar, and seed fields. New-analysis defaults move to `default_for_new_analysis()` constructors and dialog initialisers. Regenerate JSON schemas.

---

## Wave 2b — New defaults (6 PRs; depends on 2a)

- **PR 2b.1 Welch defaults (`SPD14`).** `crates/doc/src/analysis/biostats_anova.rs`, `crates/stats/src/anova/`, `crates/ui-egui`: add `OneWayMethod::WelchAnova`; new analyses default to `WelchT` / `WelchAnova`; "Why this default?" disclosure.
- **PR 2b.2 Family-wise defaults (`SPD15`).** `crates/doc/src/analysis/multiplicity.rs`, `crates/stats/src/anova/`, `crates/ui-egui`: `GamesHowell`, `TukeyHsd`, `Dunnett`, or `HolmBonferroni` by family; screening analyses and *P*-value stacks keep FDR.
- **PR 2b.3 Graph default (`SPD13`).** `crates/doc/src/graph.rs` (`default_gdo_for_archetype`), `crates/chart/src/column_grouped/`: `ErrorBarMetric::ConfidenceInterval95` over points; no bar at *n* ≤ 3 in the default view. Update `figure-design.md` `F4.1` and chart golden tests.
- **PR 2b.4 Equivalence bounds and RMST horizon (`SPD9`, `SP1.7`).** `crates/doc/src/analysis/biostats.rs`: `reason: Option<String>` on `EquivalenceSpec`; no prefill. `crates/stats/src/survival.rs`, `crates/ui-egui`: median survival with CI beside the hazard ratio; new RMST analyses require `rmst_horizon` (saved projects keep `tau_is_default`, labelled data-derived).
- **PR 2b.5 Rounding (`SPD1`).** `docs/interface-design.md` `I6.10`, `crates/ui-egui`, `crates/engine` formatters: SE-driven estimate rounding and the adaptive *P* schedule; full precision in storage, copy, and export.
- **PR 2b.6 Fold-change ratios (`SPD16`).** `crates/stats/src/two_group/`, `crates/stats/src/anova/`, `crates/engine/src/methods_report/`.

---

## Wave 3 — Design provenance & unit integrity (5 PRs)

- **PR 3.1 Study fields (`SPD11`, `SP8.5`).** `crates/doc/src/analysis.rs`, `crates/engine`, `crates/ui-egui`: `study_intent: Option<StudyIntent>`, `experimental_unit: Option<String>`, `target_estimand: Option<String>` on `AnalysisSpec`.
- **PR 3.2 ROC cutpoint (`SPD12`).** `crates/doc/src/analysis/`, `crates/stats/src/roc.rs`, `crates/ui-egui`: optional pre-specified cutpoint; exploratory label on data-chosen cutoffs; optimism note when `min(n_cases, n_controls) <= 50`.
- **PR 3.3 Nested graphs and legend line (`R24.8`, `SP2.3`).** `crates/chart/src/column_grouped/mod.rs`, `crates/chart/src/scales/`, `crates/engine/src/methods_report/`.
- **PR 3.4 Independent runs and trajectories (`SP3.6`, `SP3.7`, `SP2.4`).** `crates/stats/src/anova/`, `crates/engine`, `crates/chart`, `crates/ui-egui`: flag singular or unreliable mixed fits without simplifying them.
- **PR 3.5 Exclusions, normalisation note, final quietness pass (`SP5.1`–`SP5.3`, `SPA18`, `SP10`).** `crates/engine/src/methods_report/`, `crates/ui-egui/src/`.

---

## Wave 4 — Curve fitting (waits for curve fitting to unpin)

- **PR 4.1 ROUT all-points fit (`SPD4`).** `crates/fit/src/result.rs`, `crates/fit/src/solver/`, `crates/ui-egui`: when `OutlierHandling::Eliminate` removes points, keep the all-points fit and report the shift.
- **PR 4.2 Robust-fit uncertainty (`SPD10`).** `crates/fit/src/result.rs`, `crates/fit/src/diagnostics.rs`: replace `NotApplicableInRobustMode` with the estimator chosen in the scope's open call; model comparison stays disabled in robust mode.
- **PR 4.3 Dose–response guardrails (`SP6.1`–`SP6.7`).** `crates/fit/src/models/pharma.rs`, `crates/fit/src/result.rs`: exact dose 0 on linear-X 4PL/5PL; Sebaugh bend-point notice beside `append_midpoint_extrapolation_checks` (`R13.1`).
- **PR 4.4 Fit wording (`SP6.5`, `SP6.6`; after the passages are verified).** `crates/engine/src/methods_report/describe_regression.rs`: AICc wording; `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs`: display-only labels on linearising transforms.
- **PR 4.5 / 4.6 Curve contrasts (`R26.16`) and two-stage curves (`R26.17`).** `crates/fit`, `crates/engine`, `crates/ui-egui`; one PR per roadmap ID.

---

## Wave 5 — Fast-follow (2 PRs)

- **PR 5.1 Sensitivity comparison (`R26.12`).** `crates/engine`, `crates/ui-egui`: read-only side-by-side view with typed partial-failure handling.
- **PR 5.2 Design analysis (`R26.15`).** `crates/stats/src/power.rs`, `crates/doc`, `crates/chart`, `crates/ui-egui`: validate against Gelman & Carlin's normal-limit cases and an independent `scipy` integration oracle for finite *df*.

---

## Verification plan

- **Scoped suites:** `cargo test --locked -p curvebook-doc`; `-p curvebook-stats --test stats_suite`; `-p curvebook-fit --test fit_suite`; `-p curvebook-chart --test chart_suite`.
- **Behavioural checks:** assert on real analysis output (`Info` not `Pass`; no magnitude labels; no "significant" in AICc prose) inside the crate suites. Static text scans belong only in an existing `cargo xtask` gate, never a new subcommand without maintainer approval ([`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
- **Migration fixtures (Wave 2a):** `schema_version <= 12` files reopen with identical methods, error bars, RMST labels, and numbers; v13 analyses rerun identically, including fixed-seed resampling.
- **Workspace gates:** `cargo xtask ci quick --transitive`, `brands`, `citations`, `workflows`.
- **UI:** five-stage `WorkflowRun` tests plus `ui_screenshot` and `ui_inspect` on every UI PR ([`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes)).
