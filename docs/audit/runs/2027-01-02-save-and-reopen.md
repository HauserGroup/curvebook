# 2027-01-02 · save-and-reopen

**Now:** step 5 of 6, independent review, blind search, and `cargo xtask ci quick` · updated 11:09 · deadline 13:38
**So far:** guard proven (8 of 12 known bugs across 4 commits) · 4 found, 4 fixed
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
- 10:58 Proof on `b35155057`: caught `CB-1408`. Step 3 complete (**8 of 12** known bugs caught). Pushed branch and opened draft PR #880.
- 11:08 Step 4 complete: fixed F1–F4; verified `format_suite save_and_reopen_guard` (9 passed, 0 failed, 0.34s) and `core_suite save_and_reopen_guard` (4 passed, 0 failed, 0.03s). Moving to Step 5 (fresh Reviewer + Blind Searcher + `cargo xtask ci quick`).

## Findings

### F1: Saving a `.cbtemplate` leaks the source project's computed `ResultSheet::residual_definition`
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **Smallest case:** Run `stats.run` (`unpaired_t`) on a 2-column table, call `project.saveTemplate`, and instantiate/open the template; `result_sheets[0].residual_definition` was still `Some(...)` instead of `None`.
- **State:** fixed (unified `strip_project_data_for_template` onto `ResultSheet::clear_computed_outputs()`, which uses exhaustive destructuring)

### F2: v0.2.0 projects with legacy `major_tick_interval: 0`, negative `gap_width_pt`, or reversed `domain_clamp` still refuse to open
- **Severity:** `P1`
- **Location:** `crates/doc/src/graph/sheet.rs` (`RawGraphSheet`) and `crates/doc/src/graph/spec.rs` (`RawGraphSpec`, `GraphSpec::deserialize`)
- **Smallest case:** Open a schema-v8 `.curvebook` archive with `x_axis.segments[0].major_tick_interval = 0.0` via `open_project_bytes` / `project.open`; failed with `Json("invalid graph spec 'axis.segments.major_tick_interval': axis.segments.major_tick_interval must be > 0")` before `GraphSheet::validate_with_mode(Normalize)` could run `normalize_legacy_geometry`.
- **State:** fixed (hoisted `RawGraphSpec` to `pub(crate)` and used it in `RawGraphSheet` so load-mode `Normalize` runs `normalize_legacy_geometry` before strict validation while strict `Deserialize` stays strict)

### F3: Saving a `.cbtemplate` leaves `GraphSpec::caption` spans bound to dropped `Imported` result sheets
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **Smallest case:** A project with an `Imported` result sheet (`res-imp`) and a `GraphSheet` whose `FigureCaptionSpec` has a `LinkedClause` bound to `CaptionBindingTarget::Result { result_sheet_id: "res-imp" }`; `save_template_bytes` dropped `res-imp` but left the caption span bound to `res-imp`.
- **State:** fixed (called `caption.poison_missing_sheets(&surviving_sheets)` in `strip_project_data_for_template` whenever sheets are dropped)

### F4: `project.merge` silently binds dangling `GraphSpec::caption` sheet references to unrelated host sheets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/project/io.rs` (`collect_graph_referenced_sheet_ids`)
- **Smallest case:** Host project has `d-host`; donor project has `g-donor` whose `FigureCaptionSpec` references missing sheet `d-host`. `project.merge` failed to isolate the dangling reference, silently binding `g-donor`'s caption to the host's `d-host`.
- **State:** fixed (added `GraphSpec::caption` binding traversal to `collect_graph_referenced_sheet_ids`, also covering `collect_slice_referenced_sheet_ids`)

## Final report
