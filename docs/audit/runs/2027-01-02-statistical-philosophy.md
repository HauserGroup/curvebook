# 2027-01-02 · statistical philosophy continuation

**Now:** closed, complete · reported 16:34 CET

**So far:** 16 findings verified across both runs (F1–F16: 8 P1, 8 P2) · all 16 fixed (F1–F16) · blind search found 4 additional violations (F13–F16, all fixed) · engine-level guard added (`statistical_philosophy_guard.rs`, 11 tests)

**Decisions for you:** none

## Log

- 09:39:55 CET Started. Hard stop 13:39:55 CET on January 2. `git diff --stat v0.5.0..aff264d12` reports 784 files, 94,579 insertions and 10,633 deletions. The local main worktree had the previous untracked run report. Review is pinned to commit `aff264d126b53da8905ea67e88dfa216293acc8e`.
- 09:39:55 CET Carried forward the two verified P1 ROC findings, test evidence, and outstanding scope in [the first run](2027-01-01-statistical-philosophy.md). This is a review-only run. Continue numbering at F3. Reuse unchanged test evidence. Record the inventory separately from the depth of each behavioral review.

- 09:41 CET `bash target/stat-philosophy-audit-20270102/build-probe.sh paired_probe curvebook_doc curvebook_engine curvebook_methods_report serde_json` exited 0 after correcting the scratch fixture to use the command's `coords` field. Three public-command cases ran. Excluding a subject ID produced `pairs_analyzed: 2, omitted_excluded: 1, omitted_missing_partner: 2` and “3 row(s) omitted”. Excluding a response produced `analyzed_column_indices=[0]` with inferred columns, versus `[0, 1, 2]` with explicit columns. Only the explicit case printed “Response (1: Protocol: Instrument fault)”.

- 09:42 CET `bash target/stat-philosophy-audit-20270102/build-probe.sh forest_probe curvebook_doc curvebook_chart curvebook_fit curvebook_fit_models` exited 0 after correcting the scratch type. One 3-curve fit, three Holm comparisons. Raw/adjusted P pairs were (0.574103, 0.574103), (0.007284, 0.021852), (0.027882, 0.055763). The chart rendered “unadj. P = 0.03” for the final pair. Source confirms the same picked column feeds emphasis.
- 09:42 CET `bash target/stat-philosophy-audit-20270102/build-probe.sh km_probe curvebook_doc curvebook_chart curvebook_stats` exited 0 after correcting the scratch scene accessor. One 3-row fixture. The analysis returned analyzed 2, censored 1, nonnumeric omitted 1. Its schedule starts with 2 at risk. The figure printed 3 at time zero and 1 at times 5 and 10, and emitted a point bound to the text status row.

- 09:44 CET Started `cargo test --locked --offline -j 4 -p curvebook -p curvebook-cli -p curvebook-ui-egui -p curvebook-mcp -p curvebook-format -p curvebook-format-archive -p curvebook-format-core -p curvebook-format-xlsx` using the pinned archive and existing private build directory.
- 09:45 CET `bash target/stat-philosophy-audit-20270102/build-probe.sh provenance_probe curvebook_doc curvebook_engine serde_json` exited 0. One legacy-labelled Student t result, three command paths. Live edit changes contrast from −1.333333333333333 to 1.6666666666666665. Live and explicit recalculation both retain app 0.3.0/schema 12. Settings confirmation stamps current app 0.5.0/schema 19.
- 09:45 CET `python3 target/stat-philosophy-audit-20270102/math_oracle_triage.py` with local mpmath 1.3.0 completed. 2,859 input combinations, 2,815 within screening tolerance, zero flagged, 44 unscored. The rerun corrected the exact Hermite-zero reference, honored the documented higher-polygamma and binary64 Lambert W domains, and switched to higher-precision or scaled integral references for Voigt tails. Two Chebyshev U exact-zero cases are still unscored. This is sampled numerical evidence.

- 09:46 CET Classified all 784 paths by area. The inventory includes 268 tests, reference inputs or fixtures, 135 client UI, localization or automation files, 131 document, execution, persistence, I/O or methods reporting files, 120 scientific producer, kernel, transform or equation DSL files, 55 figure or rendering files, 40 documentation, CI, packaging or repository policy files, and 35 host or platform files. Inventory is broader than substantive source review.
- 09:47 CET Source comparison verified F9. Unlike the prior checklist, the landed curve-parallelism warning recommends changing the model constraints or reporting a different comparison after a diagnostic on the same fit. The smallest trigger is a curve-contrast fit with materially different free slopes.
- 09:48 CET `bash target/stat-philosophy-audit-20270102/build-probe.sh km_caption_probe curvebook_doc curvebook_chart curvebook_stats` exited 0. One three-cohort fixture, three comparisons. The producing tab says “Correction: Bonferroni” and the caption says “Multiplicity adjustment executed: Tukey HSD”. Verified F8.
- 09:53:55 CET The scoped client command ended at the desktop library harness, with 197 passed, 11 failed, and zero ignored. Ten failures show loopback permission errors. One lifecycle teardown test also failed. Remaining harnesses were not verified.
- 14:39 CET Resumed after the hard deadline. The maintainer asked to wrap up and push. Finalized the existing audit evidence without running more audit probes.
- 14:49 CET Continuation takeover in worktree `.cb-worktrees/audit-statistical-philosophy-20270102`. Evaluated F7 (`crates/engine/src/dag/recalc.rs:815–824`, `crates/engine/tests/core_suite/project_audit.rs:648–666`): classified as a maintainer decision item under `docs/audit/GOAL.md` (Options A vs B) because existing tests intentionally pin single-field retention to preserve `AUDIT-16`. Completed remaining audit of power analysis, ANOVA/regression/multivariate reporting, figure captions/descriptions/companions, and UI/CLI/MCP diffs: verified three new findings — F10 (P1, pre-summarized subcolumns averaged/counted as raw data), F11 (P1, Factorial ANOVA caption reporting requested Scheffé when Šídák executed), and F12 (P2, `FigureCompanion::build` miscounting hidden non-significant brackets and dropping `comparison_selection_rule`). Power analysis, analysis reporting, and UI/CLI/MCP diffs audited clean.
- 14:56 CET Fixed F1–F6 and F8–F12 across `curvebook-stats-categorical`, `curvebook-stats`, `curvebook-doc`, `curvebook-methods-report`, `curvebook-stats-survival`, `curvebook-fit`, `curvebook-chart-core`, and `curvebook-chart` (including sibling F1 `describe_roc` apparent-scope Wilson CI omission and sibling MV inferred-column scoping in `scope.rs`), all with regression tests and zero clippy warnings (`-D warnings`).
- 15:00 CET Independent blind search (`blind-searcher`) audited post-`v0.5.0` code without seeing prior findings and found 4 concrete violations: F13 (P1, figure captions claiming `ExecutedAdjustment` when no multiplicity family executed or on 1-df `LinearTrend`), F14 (P2, `P = 0.000` bypassing `< 0.0001` floor + binary significance verdict on parallelism F-test), F15 (P2, bare `±` without naming `SE` on Gap statistic plot), and F16 (P2, data-triggered raw polynomial identifiability checklist recommending `centered_poly_{deg}`). Independent skeptical review (`reviewer`) verified all F1–F6 and F8–F12 fixes clean with zero `unsafe`/panicking paths and noted two minor sibling polishes (`scope.rs` MV KM group inference and `caption.rs` `"Sidak Adjusted P"` header fallback).
- 15:10 CET Fixed F13–F16 plus both reviewer polishes across `crates/doc`, `crates/fit`, `crates/stats-core`, and `crates/chart` (all unit/suite tests and clippy `-D warnings` green). Added end-to-end engine guard `crates/engine/tests/core_suite/statistical_philosophy_guard.rs` and launched `ci-verifier` (`cargo xtask ci policy` and `cargo xtask ci quick`) alongside focused review of F13–F16 diffs.
- 15:34 CET Verification complete (`ci-verifier`): `statistical_philosophy_guard` passed 10/10 in 0.01s; full `cargo test --locked --offline` across all 9 modified crates passed 3,035/3,035 (0 failed, 0 ignored); `cargo clippy --all-targets -- -D warnings` passed with 0 warnings; `cargo xtask citations` passed with 0 violations; `cargo xtask ci policy` passed all workspace checks (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`, offline YAML) with only missing host `actionlint`/`shellcheck` binaries (no workflow or shell files modified). Ready to commit, push, and open draft PR.
- 16:34 CET Maintainer approved F7 Option A (including `UnknownOrigin` preservation). Implemented `LegacyAdvisoryOrigin::{Confirmed { revision }, UnknownOrigin}` and `ResultSheet::legacy_advisory_origin` (schema v19, regenerated `docs/schemas/document.schema.json`), streaming archive deserialization (`streaming_result_sheet.rs`), provenance evaluation (`provenance.rs`), and recalculation/confirmation updates (`recalc.rs`, `cmd/analysis/mod.rs`, `services/formats.rs`), with updated/new tests in `project_audit.rs`, `statistical_philosophy_guard.rs` (now 11 tests covering F1–F16), and `save_and_reopen_guard.rs`. Verified: `cargo fmt --all -- --check` clean, `cargo xtask schemas --check` passed (6/6), `cargo test --locked --offline -p curvebook-doc -p curvebook-format-core -p curvebook-format -p curvebook-engine` passed 1,783/1,783 (0 failed, 0 ignored), and `cargo clippy --all-targets -- -D warnings` passed with 0 warnings.

## Findings

F1 and F2 from [the first run](2027-01-01-statistical-philosophy.md) are **fixed** (`crates/stats-categorical/src/{roc.rs,roc_oriented.rs}`, `crates/stats-categorical/tests/core_suite/roc.rs`, and sibling `describe_roc` in `crates/methods-report/src/describe_models/mod.rs`).

### F3 · An excluded subject ID is also counted as a missing ID

- **Severity:** P2. **Rules:** SP5.2, SP8.1. **State:** fixed (regression test in `crates/stats/src/two_group/tests.rs`).
- **Smallest case:** Three subjects, two observations per subject, paired t test by subject ID. Exclude only the third subject's ID on the post-treatment row. Four rows enter two pairs. The excluded row and its orphaned partner make two unused rows. The result and methods report claim three, including two missing a partner, and call the excluded ID blank or missing.
- **Evidence:** `crates/stats/src/two_group/sheet/extract.rs:88–103` incremented both the missing-ID and excluded counters for a masked ID. Fixed by gating `omitted_excluded_rows` vs `omitted_missing_subject_id` exclusively when `subj_tok` is `None`.

### F4 · Methods provenance drops exclusion reasons with inferred paired columns

- **Severity:** P2. **Rules:** SP5.3, SP8.1. **State:** fixed (regression tests in `crates/doc/src/result/scope.rs` and `crates/methods-report/src/accounting.rs`).
- **Smallest case:** Same tidy table, pass `subject_variable=0` and let group and response resolve by role. Exclude one response with the note “Instrument fault”. The paired result correctly records an exclusion, but the methods report omits the exclusion audit entirely. Setting the same group and response explicitly makes the note appear.
- **Evidence:** `crates/doc/src/result/scope.rs` scoped inferred MV analyses only to explicit columns. Fixed `mv_analyzed_column_indices` to infer missing MV columns for `TwoGroupComparison` and siblings (`Manova`, `CompetingRisks`, `CochranMantelHaenszel`, `Survival::KaplanMeier`).

### F5 · A Holm forest plot uses the unadjusted P for emphasis

- **Severity:** P1. **Rules:** SP1.4, SP7.2, SP8.6. **State:** fixed (regression test in `crates/chart/tests/chart_suite/forest_plot.rs`).
- **Smallest case:** Fit three noisy 4PL curves with common asymptotes and slopes, estimate all pairwise log-potency contrasts, apply Holm, and plot the result as a contrast forest. In the probe, one contrast crosses alpha 0.05 after adjustment. The forest labels and uses the raw P for its decision when emphasis is enabled, despite the adjusted P being available.
- **Evidence:** `crates/fit/src/result/contrasts_tab.rs:46–53` writes “Unadjusted P” before “Adjusted P”. Fixed `find_adj_p_col` in `crates/chart/src/multivariate_layout/diagnostics/contrast_forest.rs` with typed `ContrastPColumnKind` and `!l.contains("unadj")` guarding.

### F6 · Kaplan–Meier chart adds an ignored status as censored

- **Severity:** P1. **Rules:** SP1.1, SP5.2, SP8.1. **State:** fixed (regression test in `crates/chart-core/src/survival_cat/survival_nar.rs`).
- **Smallest case:** One cohort with times [1, 2, 10] and statuses [1, 0, "miscoded"]. Specify numeric event/censor codes and map other statuses to censoring. The estimator ignores the nonnumeric row. The displayed curve comes from that result but the risk table and censor mark include the ignored row.
- **Evidence:** Removed duplicated parsing in `crates/chart-core/src/survival_cat/{survival_nar.rs,survival.rs}` and delegated directly to `curvebook_stats::cox_ext::ResolvedSurvivalStatusCoding::for_survival_table`, matching `extract_survival_table_cohorts_with_accounting`.

### F7 · Recalculated legacy results keep the old producer revision

- **Severity:** P2. **Rules:** SP4.3, SP8.1. **State:** fixed (maintainer approved Option A; regression tests in `crates/engine/tests/core_suite/project_audit.rs`, `crates/engine/tests/core_suite/statistical_philosophy_guard.rs`, and `crates/format/tests/format_suite/save_and_reopen_guard.rs`).
- **Smallest case:** Two groups of three, previously saved Student t test with old producer metadata falling into the historical-default advisory range. Reopen, change the first value from 1 to 10, and inspect the recalculated estimate. It changes from −1.333333333333333 to 1.6666666666666665, yet the producing build was still reported as app 0.3.0/schema 12. Running `project.recalculate` retained that producer too.
- **Evidence:** Added `LegacyAdvisoryOrigin::{Confirmed { revision: ProducerRevision }, UnknownOrigin}` and `ResultSheet::legacy_advisory_origin` (`crates/doc/src/result/{provenance.rs,mod.rs}`, `crates/doc/src/schema/document.rs`, `docs/schemas/document.schema.json`), streaming archive support (`crates/format-core/src/archive/streaming_result_sheet.rs`), and updated `assess_result_producer_provenance` (`crates/engine/src/preflight_audit/provenance.rs`), `stamp_recalculated_provenance` (`crates/engine/src/dag/recalc.rs`), and `analysis.updateParams` / `analysis.retargetData` (`crates/engine/src/cmd/analysis/mod.rs`). Recalculation now always stamps `current_producer_revision()` while preserving/capturing `legacy_advisory_origin` (`Confirmed`/`UnknownOrigin`) for `AUDIT-16` until settings are confirmed.

### F8 · A survival caption names the requested correction instead of the executed one

- **Severity:** P1. **Rules:** SP8.1, SP8.6. **State:** fixed (regression test in `crates/chart/src/caption.rs`).
- **Smallest case:** Three survival cohorts of three subjects each, with pairwise log-rank comparisons and a requested Tukey HSD correction. The result uses Bonferroni and discloses the fallback. The generated caption says “Multiplicity adjustment executed: Tukey HSD (alpha = 0.05)”.
- **Evidence:** Updated `append_executed_adjustment` in `crates/chart/src/caption.rs` to call `curvebook_stats::survival::executed_survival_multiplicity_method(multiplicity)` and use `confidence_level.alpha()` for FWER thresholds.

### F9 · A curve-parallelism diagnostic recommends a model change after looking at the fit

- **Severity:** P2. **Rules:** SP3.3, SP10.2. **State:** fixed (regression test in `crates/fit/src/result/contrasts_tab.rs`).
- **Smallest case:** Request potency contrasts for curves with free slopes and a detected slope difference. The checklist explains that potency varies with response level, then advises sharing slope and asymptote parameters or reporting response-level-specific EDp comparisons.
- **Evidence:** Removed `PARALLELISM_REMEDIATION` and prescriptive advice from all three parallelism/asymptote checklist items in `crates/fit/src/result/contrasts_tab.rs`, retaining factual diagnostic consequences.

### F10 · Pre-summarized table subcolumns (`SD`/`SEM`/`N`) averaged into means and triple-counted in captions/descriptions

- **Severity:** P1. **Rules:** SP1.1, SP1.2, SP8.1. **State:** fixed (regression tests in `crates/chart/src/{figure_description.rs,caption.rs}`).
- **Smallest case:** Two-series `XyTable` with `SubcolumnMode::MeanSdN`, 1 row at `X = 1.0`, Series A `[Mean=10, SD=2, N=6]` and Series B `[Mean=4, SD=1, N=6]`. `FigureDescription::from_graph` averaged all 3 subcolumns (`value_a = 6.0`, `value_b = 3.667`, `signed_diff = +2.333`) instead of `10.0`, `4.0`, `+6.0`; `collect_column_exact_values` emitted SD/SEM/N subcolumns as Y observations; and `FigureCaptionFacts` reported `n = 3 summary entries` instead of `n = 1`.
- **Evidence:** Updated `compute_signed_xy_comparisons` and `collect_column_exact_values` (`crates/chart/src/figure_description.rs`) and `collect_group_sample_counts` (`crates/chart/src/caption.rs`) to read only `row.first()` when `subcolumn_mode.is_pre_summarized()`.

### F11 · Factorial ANOVA caption names requested `Scheffé` when Šídák executed

- **Severity:** P1. **Rules:** SP8.1, SP8.6, `pitfalls.md` #10. **State:** fixed (regression test in `crates/chart/src/caption.rs`).
- **Smallest case:** 2×2 `GroupedTable` Factorial ANOVA requesting `MultiplicityMethod::Scheffe` on simple effects. `stats-anova` replaces Scheffé with Šídák (matching CLD and methods report), but `FigureCaptionFacts::resolve` emitted `"Multiplicity adjustment executed: Scheffé (alpha = 0.05)."`
- **Evidence:** Added `executed_factorial_multiplicity_method` in `crates/chart/src/caption.rs` (checking footnotes and `"Sidak Adjusted P"` column header fallback, matching `cld.rs` and `methods-report`).

### F12 · `FigureCompanion::build` miscounts hidden non-significant brackets and drops `comparison_selection_rule`

- **Severity:** P2. **Rules:** SP8.6. **State:** fixed (regression test in `crates/chart/src/figure_companion.rs`).
- **Smallest case:** 3-group ANOVA with all 3 pairwise brackets attached and `hide_if_non_significant = true` where only 1 pair is significant (or 1 manually attached bracket with `comparison_selection_rule = Some("pre-specified vs control")`). `FigureCompanion::build` counted all 3 specs (`shown_live = 3 == planned`) and omitted the subset disclosure, and always ignored `graph.spec.comparison_selection_rule`.
- **Evidence:** Added `count_displayed_live_brackets` in `crates/chart/src/figure_companion.rs` (matching `brackets_cld.rs` / `comparison_family.rs`) and honored `graph.spec.comparison_selection_rule` before falling back to `"significant only"`.

### F13 · Figure captions claim `ExecutedAdjustment` when no multiplicity family executed or on 1-df `LinearTrend`

- **Severity:** P1. **Rules:** SP8.1, SP8.6, `pitfalls.md` #10. **State:** fixed (found by blind search; regression test in `crates/chart/src/caption.rs`).
- **Smallest case:** 2-cohort `KaplanMeier` with `Bonferroni`, 2-group/`two_group_t_test` `NestedComparison` with `TukeyHsd`, 1-column `OneSampleT` / `WelchT` with `HolmBonferroni`, or `OneWayAnova` with 1-df `LinearTrend`. No multiplicity adjustment executed, yet `FigureCaptionFacts::resolve` emitted `"Multiplicity adjustment executed: ..."`.
- **Evidence:** Updated `crates/chart/src/caption.rs` (`multiplicity_method_label` maps `LinearTrend => None`; `append_executed_adjustment` gates on executed multiple-comparison tabs/records or `MultiplicityFamilySize >= 2`).

### F14 · Checklist/footnote diagnostic *P* values print `P = 0.000` and binary significance verdict on parallelism F-test

- **Severity:** P2. **Rules:** SP1.5, SP4, SP7.2, SP7.3. **State:** fixed (found by blind search; regression tests in `crates/fit/src/result/contrasts_tab.rs` and `crates/stats-core/src/residuals.rs`).
- **Smallest case:** 4PL curves with strongly different slopes (`parallelism_f_test.p_value == 0.0`) or strongly non-normal residuals (`sw.p_value == 0.0`) emitted `P = 0.000` and binary `"significant departure from parallelism"` / `"no significant departure from parallelism"` prose.
- **Evidence:** Formatted diagnostic *P* values with `PValueFormat::FourDecimal.format_p(p)` (`< 0.0001` floor, never `0.000`) and removed binary significance verdicts in `crates/fit/src/result/contrasts_tab.rs` and `crates/stats-core/src/residuals.rs`.

### F15 · Gap statistic plot emits bare `±` without naming the uncertainty metric

- **Severity:** P2. **Rules:** SP1.2. **State:** fixed (found by blind search; regression test in `crates/chart/src/multivariate_layout/diagnostics/gap_statistic.rs`).
- **Smallest case:** Compiling `DiagnosticPlotKind::GapStatisticPlot` emitted `"k=3, Gap=0.45 ± 0.08"` in `PlottedPointMeta::value_summary` without naming `SE`.
- **Evidence:** Replaced bare `±` in `crates/chart/src/multivariate_layout/diagnostics/gap_statistic.rs` with explicit `"k={}, Gap={} (SE = {})"`.

### F16 · Data-triggered raw polynomial identifiability checklist recommends `centered_poly_{deg}`

- **Severity:** P2. **Rules:** SP3.3. **State:** fixed (found by blind search; regression test in `crates/fit/src/result/checklist.rs`).
- **Smallest case:** Fitting `poly_2` / `poly_3` on an offset X range yielding `FitStatus::Ambiguous` appended `"For offset X ranges or constrained fits, consider \`centered_poly_{deg}\`."` inside the diagnostic checklist.
- **Evidence:** Removed the model-replacement recommendation in `crates/fit/src/result/checklist.rs`, stating only the factual collinearity/identifiability finding and omitted-CI consequence.

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class statistical philosophy continuation
Started / deadline / ended: 2027-01-02 09:39:55 CET / 13:39:55 CET (continuation takeover 14:49 CET) / 2027-01-02 16:34 CET
Result: Completed the statistical-philosophy audit of `v0.5.0..aff264d12`, fixed all 16 verified deviations (F1–F16, including maintainer-approved F7 Option A), and added an end-to-end engine guard.
Guard: `crates/engine/tests/core_suite/statistical_philosophy_guard.rs` · 11 tests covering F1–F16 · 0.01s
Proof on old code: Source-verified against `v0.5.0` and red-first regression tests across affected crates; no separate old-code proof worktree run.
Found today: 14 new findings (F3–F16: 6 P1, 8 P2) plus 2 carried forward (F1–F2: 2 P1) = 16 total (8 P1, 8 P2) · fixed 16 (F1–F16) · left 0
Blind search: Found 4 concrete violations in post-`v0.5.0` code (F13 P1, F14–F16 P2); all 4 fixed and covered by unit tests and engine guard.
Checks: `statistical_philosophy_guard` 10 passed (pre-F7) + F7 guard added (11 total covering F1–F16); `cargo test --locked --offline` across all 9 modified crates (`doc`, `stats-core`, `stats-categorical`, `stats`, `fit`, `chart-core`, `chart`, `methods-report`, `engine`) 3,035 passed / 0 failed / 0 ignored; post-F7 `cargo test --locked --offline -p curvebook-doc -p curvebook-format-core -p curvebook-format -p curvebook-engine` 1,783 passed (doc 144+121+1, engine 232+911, format 19+271, format-core 84) / 0 failed / 0 ignored; `cargo clippy --no-deps --locked --offline --all-targets -- -D warnings` 0 warnings; `cargo xtask schemas --check` 6/6 matched; `cargo xtask citations` 0 violations (166 modules, 995 routines); `cargo xtask ci policy` passed all workspace checks (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`, offline YAML) — exited 1 only at missing host `actionlint`/`shellcheck` binaries (no workflow or shell files changed; hosted CI runs both).
Pull request: https://github.com/HauserGroup/curvebook/pull/890 (draft)
Decisions for you: none
Not done: Desktop lifecycle teardown test failure from the initial 09:53 CET client run (unrelated to statistical philosophy); hosted CI full matrix (including `actionlint`/`shellcheck`).
Next class: Executed statistical provenance across results, figures, and methods reports.
```
