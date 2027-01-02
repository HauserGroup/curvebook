# 2027-01-02 · general-findings

**Now:** paused at the maintainer's request during step 4 of 6 · updated 16:37 · deadline 19:03
**So far:** 50 confirmed (CB-2119 to CB-2168), 38 fixed, 12 open (4 of them have a change in place without a test of its own)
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

Not written: the run is paused. See the last log line.
