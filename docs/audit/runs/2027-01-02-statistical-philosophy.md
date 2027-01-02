# 2027-01-02 · statistical philosophy continuation

**Now:** audit closed with partial coverage · reported 14:39 CET · deadline 13:39:55 CET

**So far:** 784 changed files and 101 commits inventoried · F3–F9 verified (3 P1, 4 P2) · F1 and F2 carried forward

**Decisions for you:** Whether to retain the historical-method advisory after current-build recalculation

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

## Findings

F1 and F2 remain open in [the first run](2027-01-01-statistical-philosophy.md).

### F3 · An excluded subject ID is also counted as a missing ID

- **Severity:** P2. **Rules:** SP5.2, SP8.1. **State:** open, runtime verified.
- **Smallest case:** Three subjects, two observations per subject, paired t test by subject ID. Exclude only the third subject's ID on the post-treatment row. Four rows enter two pairs. The excluded row and its orphaned partner make two unused rows. The result and methods report claim three, including two missing a partner, and call the excluded ID blank or missing.
- **Evidence:** `crates/stats/src/two_group/sheet/extract.rs:88–103` increments both the missing-ID and excluded counters for a masked ID. The orphaned row increments the missing-partner count independently at lines 140–146, and lines 161–168 add both missing counts. The numerical fit retains the correct two pairs.

### F4 · Methods provenance drops exclusion reasons with inferred paired columns

- **Severity:** P2. **Rules:** SP5.3, SP8.1. **State:** open, runtime verified.
- **Smallest case:** Same tidy table, pass `subject_variable=0` and let group and response resolve by role. Exclude one response with the note “Instrument fault”. The paired result correctly records an exclusion, but the methods report omits the exclusion audit entirely. Setting the same group and response explicitly makes the note appear.
- **Evidence:** `crates/doc/src/result/scope.rs:23–27,249–267` scopes the inferred analysis to the subject column. The producer infers two additional inputs in `crates/stats/src/two_group/sheet/extract.rs:307–338`. The report scopes exclusions using `crates/methods-report/src/accounting.rs:580–581,651–655`. The DAG hashes all Multiple Variables columns, so this finding concerns provenance.

### F5 · A Holm forest plot uses the unadjusted P for emphasis

- **Severity:** P1. **Rules:** SP1.4, SP7.2, SP8.6. **State:** open, runtime and source verified.
- **Smallest case:** Fit three noisy 4PL curves with common asymptotes and slopes, estimate all pairwise log-potency contrasts, apply Holm, and plot the result as a contrast forest. In the probe, one contrast crosses alpha 0.05 after adjustment. The forest labels and uses the raw P for its decision when emphasis is enabled, despite the adjusted P being available.
- **Evidence:** `crates/fit/src/result/contrasts_tab.rs:46–53` writes “Unadjusted P” before “Adjusted P”. The matcher at `crates/chart/src/multivariate_layout/diagnostics/contrast_forest.rs:93–97` accepts the former because it contains “adjusted p”. Lines 224–250 reuse the chosen column for the decision where no explicit flag is stored. The figure also says coverage is unstated for this fit's CIs. That display gap is tracked separately from the incorrect emphasis.

### F6 · Kaplan–Meier chart adds an ignored status as censored

- **Severity:** P1. **Rules:** SP1.1, SP5.2, SP8.1. **State:** open, runtime verified.
- **Smallest case:** One cohort with times [1, 2, 10] and statuses [1, 0, "miscoded"]. Specify numeric event/censor codes and map other statuses to censoring. The estimator ignores the nonnumeric row. The displayed curve comes from that result but the risk table and censor mark include the ignored row.
- **Evidence:** `crates/stats-survival/src/cox_ext.rs:224–246` separates text in numeric-coded columns from the fallback policy. The chart duplicates parsing and applies the fallback to that text at `crates/chart-core/src/survival_cat/survival_nar.rs:307–317`. `crates/chart-core/src/survival_cat/survival.rs:479–524` uses that membership for marks and risk counts alongside the producer's fitted curve.

### F7 · Recalculated legacy results keep the old producer revision

- **Severity:** P2. **Rules:** SP4.3, SP8.1. **State:** open, runtime verified. Existing coverage deliberately expects the old revision to survive bare and automatic recalculation.
- **Smallest case:** Two groups of three, previously saved Student t test with old producer metadata falling into the historical-default advisory range. Reopen, change the first value from 1 to 10, and inspect the recalculated estimate. It changes from −1.333333333333333 to 1.6666666666666665, yet the producing build is still reported as app 0.3.0/schema 12. Running `project.recalculate` retains that producer too. Confirming settings stamps the current revision.
- **Evidence:** `crates/engine/src/dag/recalc.rs:815–824` sets new computed output to current while copying the old producer when there is an advisory. `crates/engine/tests/core_suite/project_audit.rs:648–661` pins the retention after a live edit. Historical-method advisories and calculation producer identity describe different facts.

### F8 · A survival caption names the requested correction instead of the executed one

- **Severity:** P1. **Rules:** SP8.1, SP8.6. **State:** open, runtime verified.
- **Smallest case:** Three survival cohorts of three subjects each, with pairwise log-rank comparisons and a requested Tukey HSD correction. The result uses Bonferroni and discloses the fallback. The generated caption says “Multiplicity adjustment executed: Tukey HSD (alpha = 0.05)”.
- **Evidence:** `crates/chart/src/caption.rs:667–679` reads the requested Kaplan–Meier method. `crates/stats-survival/src/survival/sheet/km_sheet.rs:974–998` resolves the executed adjustment.

### F9 · A curve-parallelism diagnostic recommends a model change after looking at the fit

- **Severity:** P2. **Rules:** SP3.3, SP10.2. **State:** open, source verified against the base.
- **Smallest case:** Request potency contrasts for curves with free slopes and a detected slope difference. The checklist explains that potency varies with response level, then advises sharing slope and asymptote parameters or reporting response-level-specific EDp comparisons.
- **Evidence:** `crates/fit/src/result/contrasts_tab.rs:14,274–313` appends this advice in response to pairwise diagnostics and the joint common-slope test. The base checklist emitted the warning alone.

## Final report

IMPROVEMENT RUN 2027-01-02 · class statistical philosophy continuation

Started / deadline / ended: January 2 at 09:39:55 CET / January 2 at 13:39:55 CET / last retained audit output January 2 at 09:53:55 CET. The report was closed after resumption at 14:39 CET.

Result: The two runs verified nine deviations in `v0.5.0..aff264d12`. All 784 paths were inventoried. Substantive review remains incomplete.

Guard: Standalone paired-accounting, nonlinear forest, Kaplan–Meier plot and caption, producer-provenance, and numerical probes. No class-wide guard added.

Proof on old code: No old-code guard run. Source comparison was used where needed to distinguish newly added paths and wording from existing behavior.

Found today: 7 new findings, 3 P1 and 4 P2. Fixed 0, left 7. Including F1 and F2 from the first run, there are 9 open findings, 5 P1 and 4 P2.

Blind search: No independent blind review was run.

Checks: First-run scoped offline command passed 4,209 tests. This run's scoped desktop, UI, CLI, MCP, and format command stopped in the desktop library harness after 197 passed and 11 failed. Ten failures were loopback permission errors and one was a lifecycle teardown failure. Remaining harnesses and hosted CI are unverified. The revised mpmath sweep scored 2,815 of 2,859 input combinations within the screening tolerance, with 44 unscored and zero flagged.

Pull request: None. The maintainer requested a branch push of the two run reports.

Decisions for you: Whether the historical-method advisory should remain after current-build recalculation, separately from the producer revision.

Not done: Full file-by-file review and cross-platform coverage. Remaining deeper checks include power's model and allocation parity, every analysis's reporting and omission path, figure export and caption parity, and UI and automation command parity. The desktop lifecycle failure was not investigated before the cutoff.

Next class: Executed statistical provenance across results, figures, and methods reports.
