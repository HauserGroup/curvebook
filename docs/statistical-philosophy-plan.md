# Implementation Plan: Adopting CurveBook's Statistical Philosophy (draft)

> **Draft engineering plan.** PR slices, crate touchpoints, migrations, and tests for the features in [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md), under the same wave names. What each feature does for users is described there and the requirements in [`statistical-philosophy.md`](statistical-philosophy.md); this file does not restate them. Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).

One concern per PR ([`AGENTS.md §3`](../AGENTS.md#3-working-defaults-should)). Every default change keeps **reopening** (stored results unchanged across versions) separate from **rerunning** (identical output on the same platform within a release, within documented tolerance across platforms; decision 15).

---

## Phase 0 — Adoption & backlog (docs only)

- **Adopted internally.** [The statistical specification](statistical-philosophy.md) is listed in [`AGENTS.md`](../AGENTS.md#before-you-start--read-by-task). The [public statement](drafts/statistical-philosophy/statement.md) is a draft.
- Keep unassigned research ideas in [the evidence ledger](statistical-philosophy-sources.md#ideas-reported) for later triage.

---

## Wave 1 — No schema change (6 PRs)

Reopened projects keep their stored result tabs; recalculated sheets gain the additions.

- **PR 1.1 Assumption checks (`SPD3`, `SPD5`) — implemented for newly calculated statistical results.** Non-rejecting diagnostics use `Info` with test-specific wording. The Student's *t* checklist reports variance concerns as a warning and keeps the selected method. Existing checks cover normality and variance, including the distinction between Levene on raw data and the variance F-test for summary data. Nonlinear fit diagnostic wording is tracked in PR 4.4.
- **PR 1.2 Effect-size CIs (`SPD7`, `SP1.1`, `SP1.4`).** Audit which estimates are primary and intended for inference and which effect sizes are descriptive supplements. In `crates/stats/src/two_group/` and `crates/stats/src/anova/`, add validated intervals for any of the paired *d*<sub>z</sub>, one-way ω², and Cohen's *f* estimates presented for inference. Document the population effect and interval method before implementation, and pin `D1` oracle cases in the statistics `core_suite`. Check that global tests describe the global hypothesis and that results answering a specific contrast show its estimate and uncertainty.
- **PR 1.3 Letter displays (`SPD6`).** `crates/chart/src/column_grouped/brackets_cld.rs`, `crates/engine/src/methods_report/`, `docs/reference/glossary.md`: generated caption and methods sentence.
- **PR 1.4 Power label (`SPD8`).** `crates/stats/src/power.rs`, `crates/ui-egui/src/egui_shell/power_studio.rs`: "Power at *n* = …" (or *n*₁/*n*₂, *N*) and a planning-only note.
- **PR 1.5 Details-drawer notes (`SPD2`, `SP7.5`, `SP8.2`).** `crates/stats/src/`, `crates/engine/src/methods_report/`: uncheckable-assumptions block, the *n* ≤ 5 note, and the unreachable-α note on exact rank tests.
- **PR 1.6 Fixed parameters and quietness pass (`SP6.2`, `SP10`).** `crates/engine/src/methods_report/describe_regression.rs`: report fixed parameters separately from bounds. `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs`, `trailing_studio/results_interpret.rs`: initial `SP10` pass.

---

## Wave 2a — Reproducibility guard (1 PR)

- **PR 2a.1 Schema v13 (`SP4.3`, `SP8.1`).** `crates/doc/src/error.rs`, `crates/doc/src/schema.rs`, and the archive migration path. Bump `CURRENT_SCHEMA_VERSION` from 12 to 13. Keep every explicitly stored setting and materialise legacy defaults only for fields the legacy schema allowed to be omitted. Verify effective method, correction, and error-bar settings against legacy fixtures. Preserve saved result tabs and executed-method records. Record whether an RMST horizon came from the data and persist its actual value when available, along with seeds for resampling that ran. Give new analyses and graphs dedicated initialisers. Regenerate JSON schemas.

---

## Wave 2b — New defaults (6 PRs; depends on 2a)

- **PR 2b.1 Welch defaults (`SPD14`).** `crates/doc/src/analysis/biostats_anova.rs`, `crates/stats/src/anova/`, `crates/ui-egui`: add `OneWayMethod::WelchAnova`; new analyses default to `WelchT` / `WelchAnova`; "Why this default?" disclosure.
- **PR 2b.2 Family-wise defaults (`SPD15`).** `crates/doc/src/analysis/multiplicity.rs`, `crates/stats/src/anova/`, `crates/ui-egui`: test the family and variance choices in `SP8.4`, including Welch comparisons with a shared control and Holm adjustment. Verify that marginal intervals remain labelled as such. Screening analyses and *P*-value stacks keep FDR.
- **PR 2b.3 Graph default (`SPD13`).** `crates/doc/src/graph.rs` (`default_gdo_for_archetype`), `crates/chart/src/column_grouped/`: `ErrorBarMetric::ConfidenceInterval95` over points; no bar at *n* ≤ 3 in the default view. Update `figure-design.md` `F4.1` and chart golden tests.
- **PR 2b.4 Equivalence bounds and RMST horizon (`SPD9`, `SP1.7`).** `crates/doc/src/analysis/biostats.rs`: `reason: Option<String>` on `EquivalenceSpec`; no prefill. `crates/stats/src/survival.rs`, `crates/ui-egui`: median survival with CI beside the hazard ratio; new RMST analyses require `rmst_horizon` (saved projects keep their explicit or data-derived horizon, with provenance determined and preserved in Wave 2a).
- **PR 2b.5 Rounding (`SPD1`).** `docs/interface-design.md` `I6.10`, `crates/ui-egui`, `crates/engine` formatters: SE-driven estimate rounding and the adaptive *P* schedule; full precision in storage, copy, and export.
- **PR 2b.6 Fold-change ratios (`SPD16`).** `crates/stats/src/two_group/`, `crates/stats/src/anova/`, `crates/engine/src/methods_report/`.

---

## Wave 3 — Design provenance & unit integrity (5 PRs)

- **PR 3.1 Study fields (`SPD11`, `SP8.5`).** `crates/doc/src/analysis.rs`, `crates/engine`, `crates/ui-egui`: `study_intent: Option<StudyIntent>`, `experimental_unit: Option<String>`, `target_estimand: Option<String>` on `AnalysisSpec`. Check the reported unit count with the labels left blank and retain post-selection labels regardless of declared intent.
- **PR 3.2 ROC cutpoint (`SPD12`).** `crates/doc/src/analysis/`, `crates/stats/src/roc.rs`, `crates/ui-egui`: optional pre-specified cutpoint; exploratory label on data-chosen cutoffs; optimism note when `min(n_cases, n_controls) <= 50`.
- **PR 3.3 Nested graphs and legend line (`R24.8`, `SP2.3`).** `crates/chart/src/column_grouped/mod.rs`, `crates/chart/src/scales/`, `crates/engine/src/methods_report/`.
- **PR 3.4 Independent runs and trajectories (`SP3.6`, `SP3.7`, `SP2.4`).** `crates/stats/src/anova/`, `crates/engine`, `crates/chart`, `crates/ui-egui`: flag singular or unreliable mixed fits without simplifying them.
- **PR 3.5 Exclusions, normalisation note, final quietness pass (`SP5.1`–`SP5.3`, `SPA18`, `SP10`).** `crates/engine/src/methods_report/`, `crates/ui-egui/src/`.

---

## Wave 4 — Curve fitting (waits for curve fitting to unpin)

- **PR 4.1 ROUT all-points fit (`SPD4`).** `crates/fit/src/result.rs`, `crates/fit/src/solver/`, `crates/ui-egui`: when `OutlierHandling::Eliminate` removes points, keep the all-points fit and report the shift.
- **PR 4.2 Robust-fit uncertainty (`SPD10`).** `crates/fit/src/result.rs`, `crates/fit/src/diagnostics.rs`: replace `NotApplicableInRobustMode` with the estimator chosen in the scope's open call; model comparison stays disabled in robust mode.
- **PR 4.3 Dose–response guardrails (`SP6.1`–`SP6.7`).** `crates/fit/src/library/pharma.rs`, `crates/fit/src/result.rs`: exact dose 0 on linear-X 4PL/5PL; Sebaugh bend-point notice beside `append_midpoint_extrapolation_checks` (`R13.1`).
- **PR 4.4 Fit wording (`SPD3`, `SP6.5`, `SP6.6`, `SP7.3`).** Apply the informational status to non-rejecting nonlinear fit diagnostics in `crates/fit/src/result.rs`. Review AICc wording in `crates/engine/src/methods_report/describe_regression.rs` and display-only labels on linearising transforms in `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` after verifying the provisional passages.
- **PR 4.5 / 4.6 Curve contrasts (`R26.16`) and [two-stage curves](ROADMAP.md#r2617-two-stage-comparison-of-independent-experiment-curves) (`R26.17`).** `crates/fit`, `crates/engine`, `crates/ui-egui`. For two-stage curves, verify in the GUI that the screening view retains failed, flagged, and excluded runs. Cover paired and unpaired selections in engine round-trip tests and check that the pooling method, selected runs or pairs, and independent count appear in the report. Check that outcome-driven run selection is labelled post-selection. One PR per roadmap ID.

---

## Wave 5 — Fast-follow (2 PRs)

- **PR 5.1 Sensitivity comparison (`R26.12`).** `crates/engine`, `crates/ui-egui`: read-only side-by-side view with typed partial-failure handling.
- **PR 5.2 Design analysis (`R26.15`).** `crates/stats/src/power.rs`, `crates/doc`, `crates/chart`, `crates/ui-egui`: validate against Gelman & Carlin's normal-limit cases and an independent `scipy` integration oracle for finite *df*. Keep the shifted-*t* approximation separate from exact test power. Verify that each displayed set of three measures uses one sampling model and decision rule (`SP11.1`).

---

## Verification plan

- **Scoped suites:** `cargo test --locked -p curvebook-doc --test doc_suite`, `cargo test --locked -p curvebook-stats --test core_suite`, `cargo test --locked -p curvebook-fit --test core_suite`, and `cargo test --locked -p curvebook-chart --test chart_suite`. For calculation changes, run the owning crate’s unit tests as well.
- **Behavioural checks:** assert on real analysis output (`Info` not `Pass`; no magnitude labels; no "significant" in AICc prose) inside the crate suites. Static text scans belong only in an existing `cargo xtask` gate, never a new subcommand without maintainer approval ([`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
- **Migration fixtures (Wave 2a):** Files with schema versions through 12 reopen with identical stored methods, error bars, RMST labels, and numbers. With the same inputs, settings, and recorded seeds, v13 analyses rerun identically on the same platform within a release. Cross-platform verification uses documented numerical tolerances.
- **Workspace gates:** `cargo xtask ci quick --transitive`, `brands`, `citations`, `workflows`.
- **UI:** five-stage `WorkflowRun` tests plus `ui_screenshot` and `ui_inspect` on every UI PR ([`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes)).
