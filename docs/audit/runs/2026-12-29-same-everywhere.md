# 2026-12-29 · same-everywhere

**Now:** step 4 of 6, verifying findings and fixing shared causes · updated 13:07 · deadline 19:52
**So far:** guard proven (3 of 3 known bugs caught) · 2 live findings confirmed, auditing more entry points
**Decisions for you:** none

## Log
- 12:52 Started. Deadline 19:52 CET (7 hours). `origin/main` is `402f78d74` (CI run `52514092556` in progress; latest completed CI run `52510781195` on `9fba667eb` failed). Open run PRs: 1 (`#738`; user specified no limit on PRs). Created worktree `.cb-worktrees/run-2026-12-29-same-everywhere` on branch `bugfix/run-2026-12-29-same-everywhere`.
- 13:02 Step 2 complete (first pass). Guard built in `crates/engine/tests/core_suite/same_everywhere_guard.rs` (6 tests, 0.07s). On today's code: 4 passed, 2 failed (`xy` explicit default graph kind diverges from omitted kind; `analyze.run` silently accepts unknown keys). Step 3 underway: proving guard against `350d33f6c` (CB-2083), `cda244eab` (CB-2057), and `c77d6cf1f` (CB-2111).
- 13:07 Step 3 complete: guard proven 3 of 3 on old commits with zero adaptations (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-same-everywhere-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite same_everywhere_guard -- --nocapture`):
  - `cda244eab` (CB-2057): `2 passed; 4 failed` (0.07s) — caught `col-1`, `col-paired`, `grp-1`, `nest-1` diverging in `[series]` when naming default `kind` (all 4 flip to ok on `350d33f6c`).
  - `350d33f6c` (CB-2083): `2 passed; 4 failed` (0.07s) — caught `math` transform with only `x_transform: "log10"` altering Y from `20` to `1.3010299956639813` (flips to ok on `c77d6cf1f`).
  - `c77d6cf1f` (CB-2111): `3 passed; 3 failed` (0.07s) — caught `bland_altman` ignoring `selected_data_sets: [2, 3]` and analyzing `"A vs. B"` instead of `"C vs. D"` (flips to ok on today's code).
  Pushing branch and opening draft PR; moving to Step 4.

## Findings

### F1: Naming default graph kind `"xy"` produces different series than omitting `kind`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`exec_graph_create`, `exec_graph_initialize`)
- **Smallest case:** Create an `Xy` table `xy-1`, then run `graph.create` with `{ "source_sheet_id": "xy-1" }` vs `{ "source_sheet_id": "xy-1", "kind": "xy" }` (or `graph.initialize` with `"kind": "xy"`). The resulting graph `[series]` spec diverges.
- **State:** open (fixing next).

### F2: `analyze.run` silently ignores all parameters including unknown keys
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (`AnalyzeRunParams`, `exec_analyze_run`)
- **Smallest case:** Call `Session::execute("analyze.run", json!({ "__same_everywhere_unknown_option__": true }))` — succeeds instead of returning `ErrorCode::BadInput`.
- **State:** open (fixing next).

## Final report
