# CurveBook Audit Ledger

Append-only ledger for verified code-audit findings. Once findings are remediated, distill recurring classes into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md) and reset this ledger.

## Rules

- **Audit Passes:**
  1. **Pass 1:** Bugs and unintended behaviour
  2. **Pass 2:** Hardening and robustness
  3. **Pass 3:** Performance
  4. **Pass 4:** Simplification and maintainability
- **Severity Scale:**
  - `P0` — Crash, data loss, corruption, or security bypass
  - `P1` — Wrong scientific/statistical result, major functional bug, or severe robustness gap
  - `P2` — Moderate bug, edge-case gap, or meaningful performance/maintainability issue
  - `P3` — Minor issue or low-risk cleanup
- **Finding IDs:** Sequential starting at `CB-1408` (`CB-001`–`CB-1407` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md)). Zero gaps or duplicates.

### Entry Template

```markdown
### CB-NNN — Short description
- **Severity:** `P1` | `P2` | `P3`
- **Location:** `path/to/file.rs:line` (`symbol`)
- **Evidence:** What the code does and why it is wrong.
- **Trigger / Impact:** Concrete scenario and user/system impact.
- **Suggested Fix:** Minimal, targeted remediation.
```

---

## Findings

### Audit wave `70a9bb6d..770073d4` (Passes 1–4)

_Line numbers in this wave refer to `770073d4`. Scope: every non-moved line added or changed in `70a9bb6d..770073d4` (chiefly the #588 remediation commit `b1afc5be`, plus `594f3acd`, `770073d4`, and the `harfrust`/`vello_cpu` bumps), including a check of each wave-1 finding (`CB-1335`–`CB-1377`) that #588 marks as remediated; an incomplete fix is recorded as a new finding. Findings are appended here as each area is verified._

### Audit wave PRs `#590`–`#607` (`4674f475..bf3ec824`, Pass 1)

_Line numbers in this wave refer to `bf3ec824` unless a PR head SHA is given. Scope: every line added or changed by PRs #590–#607 as landed on `main` (`4674f475`, `c0dbbbbf`, `75b88be1`, `03f3da18`, `5776f9b7`, `43e6c4ff`, `330c8e5d`, `b5ab9799`, `3cf2a6fc`, `476f061e`, `f97764aa`, `90a9f231`, `fbeacf9e`, `89e8971c`, `1cab69bd`, `1ca823f0`, `7e269638`), the direct `main` commits `c64707f1` and `bf3ec824`, and open PR #607. Pass 1 only (bugs and unintended behaviour). Module-split PRs are checked for lines that were removed without reappearing. Findings are appended as each PR is audited._

#### PR #599 (`03f3da18`)

### CB-1408 — v13→v14 migration keeps the old `12.0 pt` protrusion-grid gutter sentinel as an explicit override
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/migration.rs:128` (`migrate_v13_to_v14`); `crates/doc/src/layout_grid.rs:152`; `crates/chart/src/multivariate_layout/protrusions.rs:623`
- **Evidence:** #599 turned `ProtrusionGridSpec::{col_gap_pt,row_gap_pt}` from `f64` (default `12.0`, always serialized, where `12.0` meant "inherit `LayoutSpec::{col,row}_gutter_pt`") into `Option<f64>` (`None` inherits). Every older file therefore stores `"col_gap_pt": 12.0`, which now deserializes as `Some(12.0)`. `migrate_v13_to_v14` strips the other v13 default sentinels (error bars, `bracket_step_pt`, CLD `offset_pt`) but never touches `layout_sheets[].spec.protrusion_grid`.
- **Trigger / Impact:** Open a pre-v14 layout whose layout gutter is not `12 pt` (e.g. `col_gutter_pt = 24`) with the protrusion grid enabled: the grid now uses `12 pt` gutters instead of the layout gutter it rendered with before, silently changing figure geometry; later edits to the layout gutter no longer reach the grid.
- **Suggested Fix:** In `migrate_v13_to_v14`, remove `protrusion_grid.col_gap_pt` / `row_gap_pt` when they equal `12.0` (within `1e-9`), and add a migration test with a non-default layout gutter.

### CB-1409 — Archetype conversion skips spec remapping for frozen result sheets, leaving stale column indices
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:197` (`remap_result_and_graph_dependents`)
- **Evidence:** #599 added `|| rs.frozen` to the skip condition, so a frozen result sheet's `analysis` column references and `eliminated_outliers[].col` are not passed through `remap_analysis_spec_for_conversion` / `plan.map_one`. The new pre-check in `exec_convert_archetype` only refuses conversions where a frozen result would be *broken*; results whose columns are merely renumbered pass the check and keep the old indices.
- **Trigger / Impact:** Freeze a result that analyses columns of a sheet, convert that sheet to an archetype whose column plan reorders/renumbers columns, then unfreeze: the recalculated analysis reads the wrong columns (and outlier exclusions point at the wrong column) with no warning — a wrong scientific result.
- **Suggested Fix:** Keep remapping the spec and outlier references for frozen sheets (they are references, not computed outputs), or refuse the conversion when any frozen result references the converted sheet.

### CB-1410 — Re-freezing an already frozen, stale result sheet fails with `Conflict`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs:114` (`set_sheet_frozen_typed`)
- **Evidence:** The new guard rejects `frozen == true` whenever `status != UpToDate`. A sheet that is already frozen and has become `FrozenStale` (the normal state after an upstream edit) fails the guard, so `sheet.freeze` is no longer idempotent.
- **Trigger / Impact:** A script or MCP agent that calls `sheet.freeze` on all results (or the GUI toggle state replaying freeze) gets `Conflict: cannot freeze result sheet … while its status is FrozenStale` for sheets that are already frozen.
- **Suggested Fix:** Return early (no-op success) when `rs.frozen` is already `true`, or allow `FrozenStale` when `rs.frozen`.

#### PR #595 (`4674f475`)

### CB-1411 — Removing the thread-local LegacyV1 axis mode drops it for estimation-plot and fallback axes
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/two_group.rs:388`, `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/multi_group.rs:297-447`, `crates/chart-core/src/column_grouped/mod.rs:621-625`, `crates/chart-core/src/histogram.rs:444-445`
- **Evidence:** #595 deleted `scales::with_legacy_v1_axis_mode(...)`, which wrapped every graph compile in `compile_graph_*` (including `on_multivariate`), and replaced it with an explicit `legacy_v1` argument on `build_with_legacy_v1_mode` / `build_exact_with_legacy_v1_mode`. Only the chart-core XY, column/grouped, histogram and survival paths were migrated; the remaining `SegmentedAxis::build` / `build_exact` calls now hard-code `legacy_v1_axis_mode = false`, enabling the UnifiedV1 `prev_nice_linear_step` tick tightening and zero-clamped autorange.
- **Trigger / Impact:** A migrated (pre-v12, `LegacyV1`) Gardner–Altman / Cumming estimation plot changes its effect-axis ticks after upgrading, breaking the `F2.11` "LegacyV1 renders bit-identically" guarantee.
- **Suggested Fix:** Pass `matches!(graph.spec.figure_style.profile, LegacyV1)` through the remaining call sites (or make the non-legacy `build`/`build_exact` crate-private so every caller must choose).

### CB-1412 — K-means validity "ULP dust" floor uses raw-coordinate scale on Cosine/Pearson distance matrices
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:683` (`PrecomputedValidityContext::build`), used at `:626` (`compute_dunn_index`) and `:966` (McClain, point-biserial)
- **Evidence:** `dist_floor = 64·ε·max|x|` is derived from the raw coordinates, but Dunn, McClain and point-biserial compare it with entries of `dist_mat`, which is built with the user-selected `ClusterDistance` (`pairwise_distance_matrix(rows, distance)` at `:1472`). Cosine and Pearson distances are bounded in `[0, 2]` regardless of coordinate magnitude, so the floor is in the wrong units.
- **Trigger / Impact:** Cluster raw intensities around `1e10`–`1e13` (e.g. mass-spec or count data) with Cosine distance: `dist_floor` becomes `1e-4`–`0.1`, larger than typical cosine diameters/means, so Dunn, McClain and point-biserial are silently reported as missing (`None`) and drop out of the consensus-k vote.
- **Suggested Fix:** Derive the distance floor from the distance matrix itself (e.g. `64·ε·max_dist`) for non-Euclidean metrics, and keep the coordinate-scale floor only for Euclidean/WCSS quantities; add a Cosine test with large-magnitude rows.

#### PR #601 (`1cab69bd`)

### CB-1413 — Symbol-shape inspector resolves the selected series' shape cycle against slot `0`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/series_controls.rs:222` (`render_symbol_controls`, `uniform_shape`)
- **Evidence:** `uniform_shape` calls `resolved_series_marker(doc, gs, s, i)` with `i` from `targets.iter().enumerate()`. When "apply to all" is off, `targets` is `std::slice::from_ref(series)` (`data_tab/mod.rs:364`), so `i == 0` instead of `sel_idx`. `resolved_series_marker` uses `series.palette_slot.unwrap_or(series_idx)` to pick both the default shape and the custom `shape_cycle` entry.
- **Trigger / Impact:** With a graph-level custom marker shape cycle and a series whose `palette_slot` is `None` (e.g. built before slot binding, or imported), selecting series 2 highlights the shape chip for slot 0 instead of the shape the chart actually draws, so the inspector disagrees with the canvas.
- **Suggested Fix:** Enumerate with the real series index (`if apply_all { i } else { sel_idx }`), as `sample_marker` already does with `sel_idx`.

#### PR #604 (`1ca823f0`)

### CB-1414 — Per-frame `follow_locale` font reinstall drops the `--ttf-font` UI font override
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window.rs:570` (per-frame call), `crates/ui-egui/src/egui_shell/fonts/mod.rs` (`follow_locale`), `apps/curvebook/src/gui_window/scale_and_app.rs:22-44` (`build_egui_font_definitions` / `install_desktop_font_definitions`)
- **Evidence:** At startup the desktop installs `default_egui_font_definitions_cached()` with the validated `--ttf-font` bytes prepended as `cli-ttf-override` to both `Proportional` and `Monospace`, via `install_font_definitions`, which records `CjkFontPrecedence::Default`. #604 now calls `follow_locale(&ctx, &win.app().locale)` every frame. Whenever the active locale maps to a different precedence group (`ja`, `ko`, `zh-CN`, `zh-TW`), or later when the user switches between groups, `follow_locale` calls `ctx.set_fonts(cached_font_bundle_for_precedence(target).clone())` (or a fresh build when `CURVEBOOK_FONTS_DIR` is set). Neither path knows about `cli-ttf-override`, so the user font is removed from every family.
- **Trigger / Impact:** Launch with `--ttf-font MyFont.ttf` and a Japanese/Korean/Chinese UI locale: the first frame drops the override and the UI renders in the platform fallback face. With an English locale the override survives only until the user picks a CJK locale (and switching back to English does not restore it).
- **Suggested Fix:** Keep the extra-TTF bytes on the host and re-prepend them after each precedence switch (e.g. pass a hook or the extra font into `follow_locale`), or build the CJK-ordered bundle by reordering the fallback entries inside the already-installed definitions instead of replacing them.

#### PR #606 (`7e269638`)

### CB-1415 — Help & Feedback redesign silently drops the "Copy Env Info" bug-report action
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/help_modals.rs:308` (`render_help_links_body`); removed from `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs` (`render_feedback_section`, `format_env_info`, widget `dialog.help.copy_env`)
- **Evidence:** Before #606 the Feedback & Support card had GitHub Issues, Email, and a `dialog.help.copy_env` button that copied `CurveBook <version> (<build sha>)\nOS: <os> (<arch>)` to the clipboard. The rewritten `render_help_links_body` keeps `dialog.help.github_issues` and `dialog.help.email` and adds `dialog.help.releases`, but no replacement for the env-info copy; `format_env_info` is deleted and nothing else in `crates/ui-egui/src` writes version + OS/arch to the clipboard. The PR title and tests only describe adding the Releases link.
- **Trigger / Impact:** Users filing a GitHub issue from Help & Feedback can no longer paste the exact build SHA and platform; the About dialog shows the version line but has no copy action, so bug reports lose the build identifier the triage flow relied on.
- **Suggested Fix:** Restore a "Copy environment info" action in the support card (reusing `format_about_version_line` plus `std::env::consts::{OS, ARCH}`), or record the intentional removal in the PR/STATUS notes.

#### Wave coverage (Pass 1 complete)
- Reviewed line by line with no further findings: `#604` dirty-rect partial patching (stale worker results commit only on an exact `RasterRequestKey` match), premultiplied `RasterWords` path, gallery thumbnail settle delay, pan reuse, i18n deflate catalog, screen-density PPI probe; `#605` closed-form gradients and D'Agostino rationalization; `#603`; `#602` nextest serialization; `#600` doc links; `c64707f1`; `bf3ec824`; open `#607` (SHA-pinned Actions bumps only).
- Mechanical refactors checked for removed-but-not-re-added lines: `#592`, `#594`, `#597`, `#598` (bodies identical apart from visibility, tupled parameters, and `get()` in place of indexing); `#593` (tests moved to `telemetry_tests.rs`, gate logic unchanged); `#591` (duplicate helpers were byte-identical); `#596` (127 named tests merged into matrix tests; sampled `audit_74_*` and `fa_sec13_*` assertions survive verbatim).
- Pass 2 (hunks no finding touched) found nothing new: `#599` gutter `Option` plumbing, `is_computed_readable` methods-report switch, Monte Carlo scratch unfreeze, Apply Style From error-bar roles; `#601` v13→v14 error-bar/bracket/CLD sentinel stripping and `style_overrides` flags; `#595` accept-errno split and batch-eligibility parse; `#603` checklist copy; `#605` D'Agostino `w2 - 1` rewrite.
