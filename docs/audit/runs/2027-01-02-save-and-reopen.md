# 2027-01-02 · save-and-reopen

**Now:** done (step 6 of 6) · updated 11:13 · deadline 13:38
**So far:** guard proven (8 of 12 known bugs across 4 commits) · 7 found, 7 fixed · 1,699 tests passed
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
- 11:08 Step 4 complete: fixed F1–F4; verified `format_suite save_and_reopen_guard` (9 passed, 0 failed, 0.34s) and `core_suite save_and_reopen_guard` (4 passed, 0 failed, 0.03s). Launched Step 5 (fresh Reviewer + Blind Searcher).
- 11:13 Blind Searcher found F5 (P2: saving a moved project folder clobbers portable `relative_path` against stale pre-move `source.path`).
- 11:16 Adversarial Reviewer found F6 (P2: `.cbtemplate` leaves dangling `protrusion_grid.placements` / `keep_own_axis_label_panel_ids` when dropping `Imported` panels) and F7 (P3: `graph_references_family` omits `GraphSpec::caption`), plus 3 guard-test tightenings.
- 11:22 Reproduced F5 and F6 red-first, fixed F5–F7 and tightened guards; verified `format_suite save_and_reopen_guard` (9 passed, 0 failed, 0.34s) and `core_suite save_and_reopen_guard` (5 passed, 0 failed, 0.02s).
- 11:12 (clock check) Deduplicated `FigureCaptionSpec::visit_referenced_sheet_ids` and extracted `io_tests.rs` so `xtask layers` passes cleanly; `cargo clippy --all-targets -- -D warnings` and `cargo test` passed across `curvebook-doc` (265), `curvebook-format-core` (84), `curvebook-format` (289), and `curvebook-engine` (1,061) — 1,699 tests passed, 0 failed. Updated `docs/audit/classes.md` (`save-and-reopen` -> `partial`), cleaned up proof worktree and `/tmp` build dirs, updated draft PR #880, and finalized report.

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
- **State:** fixed (added `FigureCaptionSpec::visit_referenced_sheet_ids` and wired it into `collect_graph_referenced_sheet_ids`, also covering `collect_slice_referenced_sheet_ids`)

### F5: Saving or Save As on a moved project folder clobbers portable `relative_path` on external links
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/import/provenance.rs` (`refresh_external_link_relative_paths`) and `crates/engine/src/cmd/project/io.rs` (`exec_project_save`)
- **Smallest case:** Save `old_study/proj.curvebook` linked to `old_study/data.csv`, rename `old_study/` to `new_study/`, open `new_study/proj.curvebook`, and save `new_study/proj_v2.curvebook`; `relative_path` was overwritten from `Some("data.csv")` to `Some("../old_study/data.csv")`, breaking portable link refresh on reopen.
- **State:** fixed (passed `prev_project_dir` into `refresh_external_link_relative_paths` so an existing file resolved via `prev_project_dir` + `relative_path` takes precedence over the stale pre-move `source.path`, matching `resolve_authorized_external_path`)

### F6: Saving a `.cbtemplate` leaves dangling `protrusion_grid.placements` and `keep_own_axis_label_panel_ids` for dropped `Imported` panels
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **Smallest case:** A project with a `LayoutItem::LiveTable` pointing to an `Imported` result sheet referenced by `protrusion_grid.placements` and `keep_own_axis_label_panel_ids`; `save_template_bytes` dropped the panel but kept both stale panel IDs, causing reopen to mutate the layout with load warnings.
- **State:** fixed (pruned removed panel IDs from `protrusion_grid.placements` and `keep_own_axis_label_panel_ids` in `strip_project_data_for_template`)

### F7: `graph_references_family` omits `GraphSpec::caption` sheet bindings
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs` (`graph_references_family`)
- **Smallest case:** Cloning a family (`project.cloneFamily` / `sheet.cloneFamily`) when a graph references a family sheet solely via a `FigureCaptionSpec` binding skipped cloning and remapping the graph.
- **State:** fixed (wired `FigureCaptionSpec::visit_referenced_sheet_ids` into `graph_references_family`)

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class save-and-reopen
Started / deadline / ended: 2027-01-02 09:38 CET (resumed 10:24 CET) / 13:38 CET / 11:13 CET
Result: Built and proved a v0.5.0..HEAD-focused save-and-reopen guard across .curvebook, .curvebook.d/, and .cbtemplate, fixed 7 verified bugs (1 P1, 5 P2, 1 P3) including a real v0.2.0 load blocker and moved-folder portable link corruption, and opened draft PR #880.
Guard: format_suite::save_and_reopen_guard (9 tests) + core_suite::save_and_reopen_guard (5 tests) · 14 tests · 0.36s
Proof on old code: 8 of 12 known bugs caught (CB-1408 on b35155057; CB-1441, CB-1444 on a24226ba8; CB-1553, CB-1591, CB-1592, CB-1662 on 2b4a344b1; CB-2007 on ce0a6c415) · missed: CB-1593 (500-sheet cap on 2b4a344b1 prevented building a >4 MiB manifest), CB-1661 / CB-1964 / CB-1970 (desktop-host/platform fault-injection paths outside format/engine suites)
Found today: 7 (1 P1, 5 P2, 1 P3) · fixed 7 · left 0
Blind search: Found F5 (P2: saving or Save As on a moved project folder clobbered portable relative_path against stale pre-move source.path); reproduced red-first, fixed, and closed the guard gap
Checks: `cargo xtask ci policy` checks passed (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`); `cargo clippy --locked -p curvebook-doc -p curvebook-format-core -p curvebook-format -p curvebook-engine --all-targets -- -D warnings` passed (0 warnings); `cargo test --locked -p curvebook-doc -p curvebook-format-core -p curvebook-format -p curvebook-engine` passed (1,699 passed, 0 failed: doc 143+121+1, format-core 84, format 19+270, engine 232+829). Not run: `xtask workflows` (`actionlint`/`shellcheck` not in PATH; offline YAML check passed) and full workspace transitive tests (left to hosted CI on PR #880)
Pull request: https://github.com/HauserGroup/curvebook/pull/880 (draft)
Decisions for you: none
Not done: Pre-v0.5.0 desktop-host/platform fault-injection guard coverage for CB-1661 / CB-1964 / CB-1970 (class marked `partial` in docs/audit/classes.md)
Next class: fresh-recalc (first open class in docs/audit/classes.md)
```
