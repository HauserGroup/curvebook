# 2027-01-01 · statistical philosophy

**Now:** closed with partial coverage · reported 2027-01-02 09:34 CET · deadline 2027-01-01 23:33:50 CET

**So far:** 101 commits and 784 changed files inventoried · 2 verified P1 findings · 4,209 tests passed

**Decisions for you:** none

## Log

- 19:33:50 CET Started. First command was `git diff --stat v0.5.0..HEAD` with 784 files changed, 94,579 insertions and 10,633 deletions. Base `4dbd79eaf0efe3ed60727ccef6eccd5fae8b6f82`, head `aff264d126b53da8905ea67e88dfa216293acc8e`, 101 commits. Local `main` was clean and matched the local origin tracking ref. Hard stop 23:33:50 CET on 2027-01-01.
- Adopted the reporting protocol and all final-report fields from `docs/audit/GOAL.md`. This is the requested review of a pinned landed range. The coverage unit is a changed file and behavioral change set. Evidence can include existing tests, independent targeted probes, and exact source paths. Findings are reviewed against the statistical philosophy, its known deviations, and the D1 acceptance rules where relevant.

- 19:34 CET Prepared broad offline regression suites. Checkout-local `crates/.claude` matched the Cargo workspace glob and stopped loading before compilation. Retried from a clean `git archive` of the pinned head, using a private build directory. Hosted CI status is unverified.

- 19:35 CET F1 verified by source trace. Apparent ROC plus a pre-specified threshold still emits a confirmatory cutoff tab with inferential Wilson bounds. A runtime probe will exercise the two options together.

- 19:37 CET F2 verified by source trace. The external column ROC result path bypasses the provenance-aware DeLong boundary guards. The runtime cross-entry-point check is in preparation.

- 19:40 CET `rustc --edition 2024 …/roc_probe.rs` and `…/roc_probe` exited 0 (one fixture, two scope variants plus the typed API). On controls [1, 2], cases [3, 4], cutoff 3, apparent cutoff text printed “Confirmatory classification” and two Wilson CIs [0.3423802275066528, 1]. Explicit external sheet returned AUC 1, SE 0, the same Wilson CI and exact Mann–Whitney P = 0.3333333333333333. Typed external returned AUC 1, SE None, CI None, P None, reason PerfectSeparation.

- 19:41 CET Independent exploratory `mpmath` 1.3.0 sweep ran 2,859 input combinations at 65 decimal digits. The screening tolerance was 2e-8 relative, with near-zero and domain limitations. Bessel, exponential and trigonometric integrals, Dawson, erfi, and inverse erf had no flags in the sampled cases. Domain choices and reference stability affected other flags. The run did not finish their triage. No finding was assigned from this sweep.
- 19:44:51 CET Clean pinned-head snapshot test log finished before the deadline. The final harness summaries total 4,209 passed, 0 failed, 0 ignored, 0 measured and 0 filtered out across 49 nonempty harnesses. Exact command:

  ```sh
  cargo test --locked --offline -p curvebook-math -p curvebook-fit -p curvebook-fit-models -p curvebook-stats -p curvebook-stats-core -p curvebook-stats-anova -p curvebook-stats-categorical -p curvebook-stats-multivariate -p curvebook-stats-power -p curvebook-stats-regression -p curvebook-stats-survival -p curvebook-transform -p curvebook-transform-curve -p curvebook-transform-formula -p curvebook-chart -p curvebook-chart-core -p curvebook-doc -p curvebook-engine -p curvebook-methods-report
  ```
- 2027-01-02 09:34 CET Resumed after the hard stop and closed the report using pre-deadline evidence. The latest retained audit output is timestamped 19:44:51 CET. No further audit probes were run on resumption.

## Findings

### F1 · Apparent training performance is labelled confirmatory at a fixed ROC cutoff

- **Severity:** P1. **Rules:** SP3.2, SP7, SP8.1. **State:** open, runtime verified.
- **Smallest case:** Scores fitted and evaluated on the same observations, supplied to column ROC with `evaluation_scope=ApparentInSample` and `prespecified_cutpoint=3`. Two controls and two cases suffice. The main summary suppresses inferential AUC output, but the adjacent cutoff tab calls the training classification confirmatory and prints sensitivity and specificity Wilson intervals.
- **Evidence:** `crates/stats-categorical/src/roc_oriented.rs:44` applies scope only to curve inference. Lines 72–78 evaluate and interval the cutpoint regardless of scope. `crates/stats-categorical/src/roc.rs:1006–1037` renders the CIs and confirmatory note unconditionally for this outcome. The base already used “confirmatory” in the old cutoff tab. The landed change adds the explicit apparent scope and leaves this conflicting result reachable. Existing scope test uses `prespecified_cutpoint: None` in its apparent case (line 833).
- **Expected:** Keep the declared cutoff and descriptive training counts, label the accuracy apparent, and withhold the conventional accuracy CIs or provide a separately justified validation procedure.

### F2 · External DeLong result sheets bypass the typed boundary guard

- **Severity:** P1. **Rules:** SP1.1, SP8.1, SP10.3, D1. **State:** open, runtime verified.
- **Smallest case:** Independent controls `[1, 2]`, cases `[3, 4]`, method `DeLong`, scope `ExternalValidation`. The curve is perfectly separated. The new provenance-aware entry point returns AUC 1 with all inference omitted. The result-sheet path instead builds a zero DeLong SE, a Wilson interval with effective binomial denominator 2, and a Mann–Whitney P value. A singleton external case similarly hits a hard sample-size error in the sheet while the provenance-aware entry point preserves the estimate.
- **Evidence:** `crates/stats-categorical/src/roc_oriented.rs:44–66` takes the legacy implementation for nonconstant external inputs, including the two fixture cases. Compare the public guard in `crates/stats-categorical/src/roc.rs:579–589`, the legacy fallback at lines 646–660, and the result-sheet CI label at lines 928–943. The legacy fallback predates the range. The new scope-aware result path fails to honor the new guard for an explicitly external selection.
- **Expected:** Route explicit validation scopes through consistent inference eligibility rules. Any independently valid alternative test needs explicit provenance and a method-specific reason.

## Final report

IMPROVEMENT RUN 2027-01-01 · class statistical philosophy

Started / deadline / ended: 2027-01-01 19:33:50 CET / 2027-01-01 23:33:50 CET / last recorded audit output 2027-01-01 19:44:51 CET. Report closed on resumption at 2027-01-02 09:34 CET.

Result: The landed range has two verified ROC deviations and partial statistical-philosophy coverage.

Guard: No class-wide guard was added in this review. A standalone ROC probe ran one four-score fixture through two declared scopes and the typed API.

Proof on old code: No guard proof run. Static inspection established that the cutoff wording and the DeLong fallback predate the range. The new scope-aware paths expose the inconsistencies.

Found today: 2 P1 · fixed 0 · left 2. F1 labels apparent training performance confirmatory and supplies Wilson intervals. F2 emits external DeLong-boundary inference that the typed API omits.

Blind search: No independent blind review was run.

Checks: The scoped 19-package `cargo test --locked --offline` command above passed 4,209 tests with zero failures and zero ignored. The four-score ROC probe reproduced F1 and F2. The exploratory `mpmath` sweep ran 2,859 combinations, with flag triage incomplete. Full workspace CI, hosted CI status, GUI, and cross-platform checks remain unverified.

Pull request: None. This was a review of landed code. The run file is local and uncommitted.

Decisions for you: None required for handoff.

Not done: Complete file-by-file conformance review of the 784-file range. Finish tracing paired accounting and methods provenance, fitting and potency, survival, multiplicity, import and publication paths, power, and special-function flags. Review the remaining UI and automation call sites. The test pass does not establish conformance for these paths.

Next class: ROC inference and reporting parity, as a separate follow-up.
