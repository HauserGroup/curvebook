# 2027-01-01 · export-fidelity · full scope

**Now:** ended at the deadline · handoff recorded 2027-01-02 09:35:06 CET · deadline 23:33:35 CET\
**So far:** full-scope interchange baseline 13 passed · 0 additional findings or fixes · scoped proof 12 of 19\
**Decisions for you:** 1. Authorize a named Codex model service to receive the production-source snapshot for an independent review? (Yes/No)

## Log

- 19:33:35 Started the full-scope run after completing the scoped run and its local rebase. Deadline 23:33:35 CET. The baseline v0.5.0-to-main stat has 784 changed files. Scope includes all supported surfaces and pre-v0.5.0 code.
- 19:33:54 Fetched origin/main at aff264d12. [Main CI was in progress](https://github.com/HauserGroup/curvebook/actions/runs/53180457810) and the most recent completed successful main CI was at 72f1a6f2e. One earlier run PR is open, [draft #873](https://github.com/HauserGroup/curvebook/pull/873). Created a distinct full-scope worktree and branch.

- 19:35:26 Finished setup. The initial report is committed and pushed. Carried forward the rebased scoped fixes and their report. The full run now adds coverage of the original interchange, typography, and other export surfaces.

- 19:42 Current baseline `cargo test --locked -p curvebook-format --test format_suite interchange_import_fidelity` finished as `13 passed; 0 failed; 249 filtered out; finished in 0.47s`; the fresh build took 4m 18s. Created proof worktrees at `a24226ba8` and `2b4a344b1`. Extended the guard with eight table archetypes across both interchange writers and embedded SVG shaping tables.

- 2027-01-02 09:34:07 CET Resumed after the hard deadline. Closed the run without executing further audit tests. The last confirmed progress was step 2. Prepared historical test copies had no recorded results.
- 2027-01-02 09:34:28 CET Opened the checkpoint draft [#877](https://github.com/HauserGroup/curvebook/pull/877), which overlaps the four previously verified fixes in draft [#873](https://github.com/HauserGroup/curvebook/pull/873). Independent agent review had no result. During the scoped run the requested models were unavailable and automatic approval review rejected sending the production-source snapshot to the model service.
- 2027-01-02 09:35:06 CET Archived the prepared historical proof patches in the local handoff directory and removed both proof checkouts and the private build directory. The unverified eight-archetype round-trip and SVG shaping tests remain as local edits. Marked the export-fidelity row partial on the draft branch.

## Findings

No additional finding was verified before the deadline. The [scoped run](2027-01-01-export-fidelity.md) documented and fixed four P2 findings inherited by this branch.

## Final report

```text
IMPROVEMENT RUN 2027-01-01 · class export-fidelity
Started / deadline / ended: 19:33:35 / 23:33:35 / 23:33:35 CET. Handoff recorded January 2 after resumption.
Result: The full-scope run carried forward four verified fixes and ended with full coverage incomplete.
Guard: export_fidelity_ · inherited 129 generated engine cases across 16 tests · 0.16s in the scoped run. The new interchange and SVG typography tests were unverified.
Proof on old code: 12 of 19 known bugs caught in the scoped run · outstanding: CB-1471 and CB-1780 (font layout) and CB-1473, CB-1757, CB-1758, CB-1761, CB-1762 (interchange). Historical test copies were prepared without recorded results.
Found today: 0 additional findings · fixed 0 during the full run · left 0 verified new findings. Four P2 fixes were inherited.
Blind search: No independent result. The prior attempt was blocked by model access and automatic approval review of source transfer.
Checks: cargo test --locked -p curvebook-format --test format_suite interchange_import_fidelity reported 13 passed, 0 failed, 249 filtered out in 0.47s on the full branch before the guard additions. Full-branch cargo xtask ci quick was not run.
Pull request: https://github.com/HauserGroup/curvebook/pull/877 (draft checkpoint).
Decisions for you: 1. Authorize a named Codex model service to receive the production-source snapshot for an independent review? (Yes/No)
Not done: Verify the expanded interchange and font guards, prove seven remaining historical bugs, run the 24-family backend matrix and native print/clipboard checks, and complete independent review and full-branch CI.
Next class: export-fidelity remains partial. fresh-recalc is the next open class in the work list.
```
