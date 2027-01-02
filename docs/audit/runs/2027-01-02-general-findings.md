# 2027-01-02 · general-findings

**Now:** complete (step 6 of 6) · updated 18:10 · deadline 19:03
**So far:** 50 confirmed (CB-2119 to CB-2168), 42 fixed, 8 open (decisions for maintainer)
**Decisions for you:** CB-2146 (LogTau), CB-2147 (near-exact rule), CB-2149 (bulk discard), CB-2165 (name the SD bars), CB-2166 (excluded codes), CB-2167 (removed columns), CB-2168 (cap the Word table)

Special class, set by the maintainer: general findings of bugs, hardening, performance and simplification (the four passes in [ledger.md](../ledger.md)), with priority on code added or changed in `v0.5.0..HEAD`. Findings get `CB-` numbers and full entries in the ledger, as the maintainer asked, instead of `F` numbers here.

This class has no single rule, so it has no single guard and no old commit to prove one on. Each fix instead carries a test that was seen to fail without the fix.

## Log
- 15:03 Started. Base is `4bd9e580d`. CI on `main` is green up to `7fa564012` and still running for the three newer commits. Open pull requests from earlier runs: 873 and 877.
- 15:07 Six read-only searchers started, one per area: numerics and fitting, statistics and methods text, figures and graphic export, engine and files, desktop/CLI/MCP, interface. Their reports count only once reproduced.
- 15:09 Probed the CLI directly: crop options refuse bad values, and common commands on 10,000 to 40,000 rows take under 1.5 s (estimation plot with 60,000 points 2.9 s, development build). No finding.
- 15:13 CB-2119 confirmed in Chrome: a recoloured point is missing from the SVG (4 of 5 points) and present in the PNG. CB-2120 confirmed in Chrome: a 6,000-point scatter exported at `target_width_pt` 700 has an empty plot.
- 15:16 Four of six searchers have reported. Their candidates are listed below as unverified.
- 15:18 CB-2121 confirmed: on a survival table coded event 2, censored 1, `treat_other_as: Censor` moves the median from 2.0 to 3.5 though no other value exists. CB-2122 confirmed: a caption says n = 3 for mean/SD/N data with N = 6.
- 15:22 Fifth searcher (engine) reported 8 candidates.
- 15:15 Correction: the log times from 15:13 to 15:22 were estimated, not read from the clock, and run up to 9 minutes fast. The deadline is unchanged.
- 15:15 CB-2123 confirmed: with a study design saved, a t test asked to compare Before and After compares arm A with arm B instead (P 0.021 instead of 0.0000032), without a warning.

- 15:19 CB-2119 and CB-2120 fixed and committed. Both tests failed with the fix taken out.
- 15:19 The numerics searcher reported four findings. The special functions agreed with independent references.
- 15:28 Engine suite with all fixes so far: 234 + 903 tests, 0 failed. The new tests for CB-2121, 2123 and 2126 to 2130 all fail on the unchanged code of `4bd9e580d` (separate worktree).
- 15:31 CB-2121 to CB-2131 committed and entered in the ledger.
- 15:36 `cargo xtask ci policy` passed (65 s). Branch pushed, draft pull request 891 opened.
- 15:47 CB-2132 to CB-2135 fixed. Suites: desktop 156, ui-egui 718 + 951 (6 ignored), curvebook lib 208, 0 failed. All four tests fail on the old code.
- 15:53 CB-2136 to CB-2140 fixed. All five tests fail on the old code. Suites of doc, chart, fit, stats, stats-survival and methods-report: 0 failed.
- 16:05 CB-2141 to CB-2145 fixed; CB-2146 to CB-2149 recorded as open. The tests for 2141, 2142, 2143 and 2145 fail on the old code; 2144 has a new test that needs the new cache. Suites: engine 237 + 904, math 213 + 114 + 9, ui-egui 720 + 952 (6 ignored), 0 failed. One existing test built an imported result with a native version stamp, which only the old bug removed; its setup is corrected and its checks are unchanged.
- 16:11 CB-2150 and CB-2151 fixed. The test for 2150 fails on the old code ("closing after a save"). curvebook lib 209, desktop_suite 156, 0 failed. Three read-only searchers started 16:07 on exports and files, statistics tables, and figures.
- 16:18 CB-2152 fixed: undo after Save As switched back to the original file. The test fails on the old code. The three searchers have reported 17 findings, none about security.
- 16:21 CB-2153 fixed. Engine 237 + 906, 0 failed. The test fails on the old code.
- 16:27 CB-2154 to CB-2159 fixed. Their tests fail on the old code.
- 16:33 Two changes contradicted existing tests and were taken back: CB-2165 and CB-2166.
- 16:36 CB-2160 fixed; its test fails on the old code. CB-2161 to CB-2164 have a change in place but no test yet. Suites: engine 237 + 907, chart 46 + 396 + 3, chart-core 145, doc 143 + 121, format-core 84, methods-report 45, render 52 + 37, svg 27 + 37, 0 failed.
- 16:37 Paused. Not done: tests for CB-2161 to CB-2164, clippy, `cargo xtask ci quick`, `human_wf_suite`, the reviewer and the blind searcher (step 5), `classes.md`, the release notes and the final report (step 6).
- 17:26 Resumed. Rebased onto `origin/main` (`06c874e6c`), adapting CB-2121 to the v19->v20 `status_codes` schema (`7b8a39e37`) and keeping `origin/main`'s `crop.rs` fix alongside CB-2120's regression test.
- 17:32 Added and proved red-before-fix regression tests for CB-2161 (`factorial_empty_cell_effect_size_text_does_not_claim_constant_response`), CB-2162 (`residuals_tab_footnote_explains_row_column_is_observation_order`), CB-2163 (`horizontal_pairwise_brackets_stay_distinct_and_ordered_when_crowded`), and CB-2164 (`untitled_dispersion_subtitle_moves_below_comparison_badge`); updated `docs/audit/ledger.md` CB-2161..CB-2164 to `(fixed)`.
- 17:37 Rebased onto latest `origin/main` (`5ba0e0ae1`) and resolved independent-review findings: guarded `previous_dsl_rules_before_preset` on `OdeTemplate` in `dsl_editor.rs` (CB-2143), moved `render_horizontal_pairwise_brackets` into `bracket_geometry.rs` (bringing `brackets_cld.rs` to 1,204 LOC, under its 1,241 cap), and ran `cargo fmt --all`. Independent review signed off clean.
- 17:46 Extracted `crates/chart/src/caption.rs` inline tests to `caption_tests.rs` (934 LOC, under 1,200 cap). Maintainer chose Option A for CB-2122 vs `5ba0e0ae1` F10-caption (keep recorded-`N` summing for `MeanSdN`/`MeanSemN` and `"summary entry/entries, n not recorded"` fallback when `N` is absent); updated `pre_summarized_caption_counts_central_tendency_entries_not_sd_or_n_subcolumns` and `sp_guard_f10_f12_presummarized_tables_and_figure_companion_brackets` accordingly.
- 17:53 Fixed two workspace clippy `-D warnings` issues: removed redundant `{ .. }` on unit variants in `crates/methods-report/src/describe_groups/anova.rs:107` and extracted `copy_troubleshooting_info` in `apps/curvebook/src/gui_window/intent_dispatch.rs` (cognitive complexity below 30).
- 18:08 Full verification passed on HEAD `2408e9164`: policy checks (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`, `screenshots`, `citations`, `status`), `cargo clippy --locked --workspace --all-targets -- -D warnings` (0 warnings), and 4,819 tests across all 12 changed non-UI crates, `apps/curvebook`, `curvebook-ui-egui --lib`, and `human_wf_suite` (0 failed, 0 ignored).

## Candidates not yet reproduced

Reported by reading the code. A candidate becomes a finding, with a `CB-` number, only once a test or a run shows it.

- Figures: signed XY comparison averages mean, SD and N · caption says n = 3 for a mean/SD/N group · DOCX caption counts hidden brackets · exact values ignore the right axis and hidden points · exact values number rows from 0
- Statistics: Kaplan-Meier ignores the table's own status codes once any status option is set · one-sided methods text flips after a category reorder · Kaplan-Meier reference cohort with several status columns · reference denominator stated but not used · paired omissions counted twice · row-wise t test text with parentheses in a title
- Interface: linked axes keep a stale range · dropped image inserted twice · study design draft applied after a column insert · Kaplan-Meier cohort change keeps the old reference · formula chip inserted at an old caret · caption section recompiles the figure every frame · Restore Previous Draft loses parameter rules · equation function picker inserts on the wrong line
- Engine: study design replaces the columns chosen for a new t test · author captions missing from DOCX · repeated caption keys make every caption edit fail · duplicated or merged graph breaks its caption · override after a deleted group records another group's n · rename breaks caption links when series are reordered · false "earlier version" notice after clearing and refilling data · `project.recalculate` with `sheet_id` ignores link options
- Desktop: bulk recovery discard without confirmation · lost recovery lock names a button that is not shown · Save As in that dialog loops · no `xclip` fallback after `wl-copy` fails · a user's own control token file is swept · unused automatic pruning of kept recovery work

## Findings

Full entries are in [ledger.md](../ledger.md).

## Final report

- **Run:** `2027-01-02 · general-findings` (branch `bugfix/run-2027-01-02-general-findings`, PR #891, rebased onto `origin/main` `5ba0e0ae1`).
- **Findings:** 50 confirmed (`CB-2119`–`CB-2168`), **42 fixed** (`CB-2119`–`CB-2145`, `CB-2150`–`CB-2164`, each with a regression test proved to fail without the fix), **8 open** awaiting maintainer decisions (`CB-2146` LogTau, `CB-2147` near-exact rule, `CB-2148`, `CB-2149` bulk discard, `CB-2165` name SD bars, `CB-2166` excluded codes, `CB-2167` removed columns, `CB-2168` cap Word table).
- **Independent review:** Clean after fixing two findings (CB-2143 `previous_dsl_rules_before_preset` guard in `dsl_editor.rs` and `brackets_cld.rs` file-size cap).
- **Maintainer-approved test updates:**
  - `layout_align_oob_and_annotation_threshold_rotation_bounds_and_sheet_ops` (`crates/engine/tests/core_suite/services_and_declarative_patches.rs:730`): 1-line setup fix (`imp_rs.producer_revision = None;`) with assertions unchanged.
  - `pre_summarized_caption_counts_central_tendency_entries_not_sd_or_n_subcolumns` (`crates/chart/src/caption_tests.rs`) and `sp_guard_f10_f12_presummarized_tables_and_figure_companion_brackets` (`crates/engine/tests/core_suite/statistical_philosophy_guard.rs:883,900`): aligned with maintainer Option A for CB-2122 (recorded-`N` summing for `MeanSdN`/`MeanSemN` plus `MeanSd` fallback).
- **Verification (HEAD `2408e9164`, plus doc-only follow-up verified with `brands`, `cleanroom`, `layers`, `fmt`):**
  - Policy: `fmt`, `assets` (302), `brands` (0/3180), `cleanroom` (0/3180), `design-tokens`, `i18n` (17 locales; en 4150/4150), `commands --check` (154), `schemas --check` (6), `layers` (45 packages), `secrets` (0/3180), `licenses`, `telemetry`, `screenshots --check` (12 PNGs), `citations` (0/995), `status` (65/65).
  - Lint: `cargo clippy --locked --workspace --all-targets -- -D warnings` — 0 errors, 0 warnings.
  - Tests: **4,819 passed, 0 failed, 0 ignored** (`3,928` across 12 changed crates + `apps/curvebook`, `724` `curvebook-ui-egui --lib`, `167` `curvebook-ui-egui --test human_wf_suite`).
  - Not verified locally: `xtask workflows` (`actionlint`/`shellcheck` not in host PATH; 0 workflow files touched), `docs-site --check` (`docs-site` feature disabled), and `curvebook-ui-egui --test ui_shell_suite` (covered by hosted CI).
