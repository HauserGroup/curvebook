# 2027-01-02 · save-and-reopen

**Now:** step 4 of 6, fixing F1–F4 and checking remaining v0.5.0..HEAD surfaces · updated 10:58 · deadline 13:38
**So far:** guard proven (8 of 12 known bugs across 4 commits) · 4 found, 0 fixed
**Decisions for you:** none

## Log
- 09:38 Started `save-and-reopen` run (4 h limit, deadline 13:38 CET). Paused in Step 1 because 4 `head:bugfix/run-` PRs (#873, #875, #876, #877) were open.
- 10:24 Maintainer instructed "Proceed now" (PR #875 merged; `origin/main` now at `fe3abb941`, CI `53275538685` in progress, Search/Pages green; 3 run PRs #873, #876, #877 still open). Keeping original 13:38 CET deadline.
- 10:25 Step 1 complete: created worktree `.cb-worktrees/run-2027-01-02-save-and-reopen` on branch `bugfix/run-2027-01-02-save-and-reopen` from `origin/main` (`fe3abb941`). Mapped `v0.5.0..HEAD` persistence scope (113 files).
- 10:41 First run of `format_suite::save_and_reopen_guard` caught F1 (P2: `.cbtemplate` leaks `residual_definition`) and F2 (P1: v0.2.0 legacy axis/colour values still fail `open_project_bytes`).
- 10:45 Step 2 complete: expanded guards in `crates/format/tests/format_suite/save_and_reopen_guard.rs` and `crates/engine/tests/core_suite/save_and_reopen_guard.rs`; caught F3 (P2: `.cbtemplate` leaves caption spans bound to dropped `Imported` results) and F4 (P2: `project.merge` silently binds dangling caption refs to host sheets).
- 10:52 Proof on `2b4a344b1`: caught `CB-1553`, `CB-1591`, `CB-1592`, `CB-1662`; missed `CB-1593` (500-sheet limit at `2b4a344b1`) and `CB-1661`/`CB-1964`/`CB-1970` (desktop/platform fault-injection paths).
- 10:53 Proof on `ce0a6c415`: caught `CB-2007`.
- 10:56 Proof on `a24226ba8`: caught `CB-1441` and `CB-1444`.
- 10:58 Proof on `b35155057`: caught `CB-1408`. Step 3 complete (**8 of 12** known bugs caught). Pushing branch and opening draft PR; moving to Step 4.

## Findings

### F1: Saving a `.cbtemplate` leaks the source project's computed `ResultSheet::residual_definition`
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **Smallest case:** Run `stats.run` (`unpaired_t`) on a 2-column table, call `project.saveTemplate`, and instantiate/open the template; `result_sheets[0].residual_definition` is still `Some(...)` instead of `None`.
- **State:** open

### F2: v0.2.0 projects with legacy `major_tick_interval: 0`, negative `gap_width_pt`, or reversed `domain_clamp` still refuse to open
- **Severity:** `P1`
- **Location:** `crates/doc/src/graph/sheet.rs` (`RawGraphSheet`) and `crates/doc/src/graph/spec.rs` (`GraphSpec::deserialize`)
- **Smallest case:** Open a schema-v8 `.curvebook` archive with `x_axis.segments[0].major_tick_interval = 0.0` via `open_project_bytes` / `project.open`; fails with `Json("invalid graph spec 'axis.segments.major_tick_interval': axis.segments.major_tick_interval must be > 0")` before `GraphSheet::validate_with_mode(Normalize)` can run `normalize_legacy_geometry`.
- **State:** open

### F3: Saving a `.cbtemplate` leaves `GraphSpec::caption` spans bound to dropped `Imported` result sheets
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **Smallest case:** A project with an `Imported` result sheet (`res-imp`) and a `GraphSheet` whose `FigureCaptionSpec` has a `LinkedClause` bound to `CaptionBindingTarget::Result { result_sheet_id: "res-imp" }`; `save_template_bytes` drops `res-imp` but leaves the caption span bound to `res-imp` instead of poisoning it to `CaptionBindingTarget::Broken`.
- **State:** open

### F4: `project.merge` silently binds dangling `GraphSpec::caption` sheet references to unrelated host sheets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/project/io.rs` (`collect_graph_referenced_sheet_ids`)
- **Smallest case:** Host project has `d-host`; donor project has `g-donor` whose `FigureCaptionSpec` references missing sheet `d-host`. `project.merge` fails to isolate the dangling reference, silently binding `g-donor`'s caption to the host's `d-host`.
- **State:** open

## Final report
