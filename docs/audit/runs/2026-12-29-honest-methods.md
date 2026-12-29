# 2026-12-29 · honest-methods

**Now:** step 2 of 6, `hm-groups-guard` done (9 findings F1–F9 on `main`) · waiting on `hm-checker` & `hm-models-guard` · updated 14:51 · deadline 21:28
**So far:** 1 of 3 guard lanes built (`hm-groups-guard`: 12 tests / ~450 generated cases, 5 passed, 7 failed -> 9 real bugs F1–F9) · 2 proof worktrees pre-warmed
**Decisions for you:** none

## Log
- 14:28 Started (`2026-12-29T14:28:21+01:00`, deadline `2026-12-29T21:28:21+01:00`, 7 hours).
- 14:28 `origin/main` is `402f78d74` (`Add Info sheet creation, data-sheet pairing, and Navigator creator (R34.8) (#728)`). Note: CI on `main` (`52514092556`, https://github.com/HauserGroup/curvebook/actions/runs/52514092556) is currently RED (`CI / policy`, `CI / tests (3/4)`, `CI / tests (4/4)`, `Workspace CI gate` failed; `Pages` and `Search deploy` succeeded) — will not fold unrelated `main` fixes into this run.
- 14:28 Open `bugfix/run-*` PRs: 2 (`#738` `untouched-dialogs`, `#742` `same-everywhere`; user explicitly requested continuing with `honest-methods` with no PR limit).
- 14:28 Created worktree `.cb-worktrees/run-2026-12-29-honest-methods` on branch `bugfix/run-2026-12-29-honest-methods` from `origin/main`.
- 14:30 Launched 4 workers (`hm-prover`, `hm-checker`, `hm-groups-guard`, `hm-models-guard`) across isolated lane/proof worktrees.
- 14:35 `hm-prover` finished Phase 1: traced all 4 known bugs (`CB-1855` on `2b4a344b1`, `CB-2030`/`CB-2034`/`CB-2035` on `bb86c83f5`), sent API portability notes to the 3 guard builders, and pre-warmed `core_suite` + `curvebook-testkit` in both detached proof worktrees (`118s`, `120s`) and main run build folder `/tmp/cb-run-2026-12-29-hm` (`122s`).
- 14:50 `hm-groups-guard` committed `methods_report/honest_groups` (`55cf8dd83`, 12 tests / ~450 generated cases across 20 owned `AnalysisKind` variants + status variants; clippy 0 warnings; `cargo test --locked -p curvebook-engine --test core_suite -j 8 honest_groups` -> **5 passed, 7 failed in 3.05s**). Verified 9 real `honest-methods` bugs on today's `origin/main` (`F1`–`F9`).

## Findings

### F1: `ReportScope::FullReport` on a `Failed` ResultSheet falsely claims the analysis was performed
- **Severity:** `P1` · **State:** open
- **Location:** `crates/methods-report/src/lib.rs` (`append_methods_section`)
- **What the user sees:** Generating a Full Report (`plain`/`markdown`/`latex`) on a `Failed` result sheet (e.g., empty two-group comparison) writes that the test `"was performed"` and effect sizes `"were computed"` instead of disclosing failure (`CB-112`).
- **Smallest case:** Run `TwoGroupComparison` on an empty table (`ResultStatus::Failed`) -> generate `ReportScope::FullReport`.

### F2: `ReportScope::Methods` on a `FrozenStale` ResultSheet omits staleness disclosure
- **Severity:** `P2` · **State:** open
- **Location:** `crates/methods-report/src/lib.rs` (`build_manuscript_methods_blocks`)
- **What the user sees:** Freezing a result sheet and editing its source table sets `ResultStatus::FrozenStale`, but the methods text omits any out-of-date / stale disclosure (only `ResultStatus::Dirty` is disclosed).
- **Smallest case:** Run `OneWayAnova` -> `sheet.freeze` -> `table.setCell` -> generate `ReportScope::Methods`.

### F3: Post-hoc FWER `alpha` mismatch in `OneWayAnova` and `FactorialAnova` methods text
- **Severity:** `P1` · **State:** open
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`describe_multiplicity_runs`)
- **What the user sees:** When `confidence` is `99%` (`alpha = 0.01`) and `mult.threshold` is `0.05`, the engine and multiplicity footnote execute FWER post-hoc (Tukey) at `effective_significance_alpha = 0.01`, while the methods text prints raw `mult.threshold` (`familywise alpha = 0.05`).
- **Smallest case:** Run `OneWayAnova` or `FactorialAnova` with 99% confidence and Tukey (`threshold = 0.05`) -> compare table footnote vs methods text.

### F4: Single-cohort `KaplanMeier` falsely claims Mantel-Cox log-rank comparison ran
- **Severity:** `P1` · **State:** open
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** A single-cohort Kaplan–Meier analysis has no curve comparison output, yet the methods text unconditionally states `"Survival curves were compared via Mantel-Cox log-rank test..."`.
- **Smallest case:** Run `Survival` (`KaplanMeier`) on a 1-cohort survival table -> generate methods text.

### F5: 2-cohort `KaplanMeier` with `trend_test: true` falsely claims `"log-rank test for trend"` ran
- **Severity:** `P1` · **State:** open
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** Requesting `trend_test: true` on a 2-cohort Kaplan–Meier table skips the trend test (requires `>= 3` cohorts), yet the methods text claims the log-rank test for trend was performed.
- **Smallest case:** Run 2-cohort `KaplanMeier` with `trend_test: true` -> generate methods text.

### F6: 3-cohort `KaplanMeier` with `ratio_median_ci: true` falsely claims median-survival ratio CI was computed
- **Severity:** `P1` · **State:** open
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_survival`)
- **What the user sees:** Median-survival ratio CI is only computed for 2 cohorts, yet on a 3-cohort table with `ratio_median_ci: true` the methods text unconditionally claims it was computed.
- **Smallest case:** Run 3-cohort `KaplanMeier` with `ratio_median_ci: true` -> generate methods text.

### F7: `Manova` methods text omits `Eta squared` effect sizes displayed in its univariate ResultTab
- **Severity:** `P2` · **State:** open
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_manova`)
- **What the user sees:** MANOVA computes and displays per-response `"Eta squared"` in its univariate result tab, but the methods text omits it (`CB-2035` sibling).
- **Smallest case:** Run `Manova` on a 2-response table -> compare univariate tab vs methods text.

### F8: `TwoGroupComparison` (`WilcoxonSignedRank`) omits `Rank-biserial r` displayed in its ResultTab
- **Severity:** `P2` · **State:** open
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs` (`describe_two_group`)
- **What the user sees:** Wilcoxon signed-rank computes and displays `"Rank-biserial r (descriptive)"` on its result tab, but `describe_two_group` omits it (`CB-2035` sibling).
- **Smallest case:** Run `TwoGroupComparison` (`WilcoxonSignedRank`) -> compare result tab vs methods text.

### F9: `OneWayAnova` (`Friedman`) omits executed `AsymptoticChiSquare` P-value method in methods text
- **Severity:** `P2` · **State:** open
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`describe_one_way_anova`)
- **What the user sees:** Friedman test records `RuntimePValueMethod::AsymptoticChiSquare`, but `describe_one_way_anova` ignores `res.runtime_p_value_method()` for Friedman (unlike Kruskal–Wallis).
- **Smallest case:** Run `OneWayAnova` (`Friedman`) -> compare `res.runtime_p_value_method()` vs methods text.

## Final report
