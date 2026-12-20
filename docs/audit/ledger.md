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
- **Finding IDs:** Sequential starting at `CB-1252` (`CB-001`–`CB-1251` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md)). Zero gaps or duplicates.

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

_Audit wave `v0.1.0-beta.5..8bef31c5` (Passes 1–4; initial Pass 1–2 sweep `v0.1.0-beta.5..6d4cb7fa` + Pass 1–2 delta sweep `6d4cb7fa..8bef31c5` + Pass 3–4 sweep + deep-dive Pass 1–4 sweep): 83 verified findings (`CB-1252`–`CB-1334`; 0 `P0`, 10 `P1`, 35 `P2`, 38 `P3`)._

#### Pass 1 — Bugs and unintended behaviour

### CB-1252 — Split-root path sanitization resolves relative write paths into read roots and `validate_host_write_path` accepts read-root paths
- **Severity:** `P1`
- **Location:** `crates/engine/src/path_policy/roots.rs:123-131` (`SplitRootGuards::resolve_param_key`), `crates/engine/src/lib.rs:464-468` (`Session::validate_host_write_path`), `crates/engine/src/cmd/command.rs:107-110` (`define_engine_commands!`), `crates/mcp/src/formats/mod.rs:120-149` (`sanitize_split_root_params`)
- **Evidence:** `resolve_param_key` falls back to `self.resolve_read(raw_path).or_else(|_| self.resolve_write(raw_path))` for generic keys such as `"path"` and `"dir"`. Write commands using `path_access: opt(path)` (`project.save`, `project.saveTemplate`, `project.exportPzfx`, `export.*`, etc.) call `enforce_opt_path_string("path", ...)`, which rewrites `params.path` in place via `resolve_param_key` (and `sanitize_split_root_params` does the same in MCP). Separately, `Session::validate_host_write_path` calls `enforce_path_string("path", &mut resolved)` instead of `resolve_write_path`.
- **Trigger / Impact:** Under `--automation-read-root /raw --automation-write-root /out`, any relative-path write command (e.g., `project.save { "path": "study.curvebook" }` or `export.svg { "path": "fig.svg" }`) resolves `"study.curvebook"` against `/raw` (because `guard_for_read` returns `first_matching = Some(/raw)` for any relative path), rewrites `params.path` to `/raw/study.curvebook`, and then fails with `ErrorCode::PathEscape` at `guard_for_write`. Additionally, `Session::validate_host_write_path` returns `Ok` for `/raw/...` even when `write_roots` is empty (read-only session).
- **Suggested Fix:** Distinguish read vs. write `path_access` in `define_engine_commands!` (e.g., `opt_read`/`opt_write` or derived from `Effects::WRITES_FILESYSTEM`), call `self.path_policy.resolve_write_path(raw_path, "path")` in `Session::validate_host_write_path`, and avoid rewriting relative generic `"path"` keys into read roots in `sanitize_split_root_params`.

### CB-1253 — DAG early-cutoff fingerprint cache omits spec-referenced columns when `selected_data_sets` is non-empty, leaving `BlandAltman` silently stale
- **Severity:** `P1`
- **Location:** `crates/engine/src/dag/fingerprint.rs:165-166,192-195,208-211,236-239` (`hash_source_table`), `crates/doc/src/result/scope.rs:77-80` (`analyzed_column_indices`)
- **Evidence:** `hash_source_table` sets `can_scope_columns = matches!(strategy, Stats | Fit) && !existing.analysis.selected_data_sets.is_empty()` and hashes only `analyzed_column_indices(source_ds, &existing.analysis)`. `analyzed_column_indices` short-circuits when `!spec.selected_data_sets.is_empty()` and skips explicit spec column fields (`BlandAltmanSpec::{column_a, column_b}`, `PassingBablokSpec::{x_column, y_column}`, `GlmSpec::{response_column, predictor_columns, weights}`). However, `extract_bland_altman_pairs` (`crates/stats/src/two_group/sheet/bland_altman.rs:374-410`) ignores `spec.selected_data_sets` and reads `ba.column_a`/`ba.column_b` directly.
- **Trigger / Impact:** A `BlandAltman` analysis with `column_a: 0, column_b: 1` and `selected_data_sets: [0]` hashes only column 0. Editing column 1 produces an identical `InputFingerprint`, causing early cutoff (`RecomputeOutcome::Unchanged`) and silently leaving the `ResultSheet` stale while marked `ResultStatus::UpToDate`.
- **Suggested Fix:** Union explicit spec-referenced columns into `analyzed_column_indices` even when `selected_data_sets` is non-empty (or disable `can_scope_columns` for analyses that read columns outside `selected_data_sets`).

### CB-1254 — CLD caption reports wrong significance threshold for non-FDR methods at non-95% confidence levels
- **Severity:** `P1`
- **Location:** `crates/stats/src/cld.rs:743-750` (`describe_cld_source`)
- **Evidence:** For FWER and unadjusted methods, `MultiplicitySpec::effective_significance_alpha(confidence_alpha)` (`crates/doc/src/analysis/multiplicity.rs:354-356`) uses `confidence_alpha` (e.g., `0.01` at 99% confidence) rather than `spec.multiplicity.threshold` (which defaults to `0.05`). However, `describe_cld_source` unconditionally prefers `spec_threshold` whenever it is in `(0, 1)`, ignoring `default_alpha` (`sheet.analysis.confidence_level.alpha()`) even when `spec_is_fdr == false`.
- **Trigger / Impact:** Running any FWER post-hoc analysis (e.g., One-Way ANOVA with Tukey/Games-Howell/Holm, Factorial ANOVA, ANCOVA, Nested, Kaplan-Meier) at 90% or 99% confidence with default `multiplicity.threshold = 0.05` computes CLD letters using `alpha = 0.10` or `0.01`, while `format_cld_caption` (on figures) and `describe_cld_source` (in the methods report) falsely print `α = 0.05`.
- **Suggested Fix:** When `alpha_override` is `None`, use `spec_threshold` only when `spec_is_fdr` (or `sheet.pairwise_comparisons.iter().any(|r| r.is_fdr_q)`) is true, and use `default_alpha` otherwise (matching `MultiplicitySpec::effective_significance_alpha`).

### CB-1255 — Background worker unconditionally overwrites live `Session`, losing concurrent edits and desyncing WAL
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window/background_task.rs:256,348-357` (`spawn_background_command`, `poll_background_task`), `apps/curvebook/src/gui_window/intent_dispatch.rs:261-282` (`commit_pending_intents`), `crates/ui-egui/src/lib.rs:1404-1423` (`UiApp::commit_background_command_outcome`)
- **Evidence:** `spawn_background_command` clones `win.app().session()` without recording `mutation_seq` or blocking live document mutations. `show_busy_card` (`crates/ui-egui/src/egui_shell/ui_kit/working_indicator.rs:259-336`) is a non-blocking tooltip overlay, and while `self.background.active.is_some()`, `commit_pending_intents` sets `offloaded_to_background = false` so subsequent UI intents, menu commands, shortcuts, grid/inspector edits, saves, and project opens execute synchronously on the live `Session`. When the worker finishes, `UiApp::commit_background_command_outcome` writes the stale `updated_session` outcome to the live window's journal (line 1414) and unconditionally replaces `self.session = updated_session` (line 1416).
- **Trigger / Impact:** Start any offloadable command (e.g., `analysis.run`, `fit.*`, `stats.*`, `table.importCsv`, `project.recalculate`), then edit cells, edit a graph, save (`project.save`), or open a different `.curvebook` file before the worker finishes. On completion, all intermediate edits, saves, or project switches are silently overwritten by the stale cloned session, and the stale command is appended to the live window's crash-recovery journal.
- **Suggested Fix:** Capture `spawn_mutation_seq` (and project/window identity) on `ActiveBackgroundTask`. Either reject/defer mutating intents and file-open/save commands on `task.window_id` while active (or auto-cancel the background task on any mutating command), and verify `win.app().mutation_seq() == task.spawn_mutation_seq` before journaling or swapping `self.session` (discarding the stale result with a notice if diverged).

### CB-1256 — GPU device-loss recovery flag bypasses unsaved-changes close prompt without a journal or after non-fatal GPU errors
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window.rs:323-347,895-904` (`poll_pending_device_lost`, `handle_close_request`), `apps/curvebook/src/gui_window/scale_and_app.rs:772-807` (`install_wgpu_device_error_handlers`), `apps/curvebook/src/desktop_host/session.rs:810-821` (`DesktopWindowSession::checkpoint_recovery_journal`)
- **Evidence:** (a) `checkpoint_recovery_journal()` returns `Ok(())` as a no-op when `self.recovery_journal` is `None` (e.g., `CURVEBOOK_NO_PREFS=1` or journal init failure), so `poll_pending_device_lost` sees `failed == 0` and sets `self.graphics.device_lost_recovered = true` even when nothing was written to disk. (b) `install_wgpu_device_error_handlers` routes both `set_device_lost_callback` and `on_uncaptured_error` into the same `pending_device_lost` slot, latching `device_lost_recovered = true` permanently even on a non-fatal validation or transient OOM error. (c) `handle_close_request` (lines 899-904) returns early with `close_confirmed = true` whenever `device_lost_recovered` is set, skipping both `flush_pending_studio_edit` and the unsaved-changes close prompt.
- **Trigger / Impact:** Unsaved user edits are silently discarded on window close if recovery journals are disabled/unavailable when a GPU error fires, or if a non-fatal `on_uncaptured_error` fires early in a session and the user continues editing before closing.
- **Suggested Fix:** Separate fatal `device_lost` from non-fatal `uncaptured_error` so only actual device loss arms close-prompt bypass; have `checkpoint_recovery_journal` report whether a journal was actually checkpointed (treating `recovery_journal.is_none()` on a dirty window as unrecovered so `device_lost_recovered` stays `false`); and on close, if edits occurred after the checkpoint or pending studio edits exist, flush/re-checkpoint or keep the close prompt.

### CB-1257 — CLD caption reports spec-intent test name instead of executed fallback for Welch ANOVA and Kruskal–Wallis / Friedman
- **Severity:** `P2`
- **Location:** `crates/stats/src/cld.rs:699-708` (`describe_cld_source`)
- **Evidence:** Unlike `effective_multiplicity_spec_for_tab` (`crates/stats/src/anova/posthoc/families.rs:39-54`): (a) for `OneWayMethod` variants where `uses_welch_unequal_variances()` is true (`WelchAnova`, `BrownForsytheAndWelch`, `LognormalWelch`, `LognormalWelchBf`), `TukeyHsd`/`NewmanKeuls`/`Duncan` execute `GamesHowell`, yet `describe_cld_source` emits `"Tukey's HSD"` / `"Newman–Keuls test"` / `"Duncan's multiple range test"`; (b) for `KruskalWallis`/`Friedman`, non-FDR parametric methods (e.g., `TukeyHsd`, `Bonferroni`, `Dunnett`, `GamesHowell`) execute Dunn's rank-sum test, yet `describe_cld_source` only maps `None | DunnRankSum` to `"Dunn's rank-sum test"` and emits the parametric spec name for all other methods.
- **Trigger / Impact:** Any CLD generated from Welch ANOVA with `TukeyHsd`/`NewmanKeuls`/`Duncan` or Kruskal–Wallis/Friedman with a parametric post-hoc spec prints a false test name in the CLD caption and methods report.
- **Suggested Fix:** Mirror `effective_multiplicity_spec_for_tab` in `describe_cld_source`: map `spec.method.uses_welch_unequal_variances()` + `TukeyHsd | NewmanKeuls | Duncan` to `GamesHowell`, and map `is_rank` + non-FDR methods to `"Dunn's rank-sum test"`.

### CB-1258 — Run-blocked ANOVA on `GroupedTable` ignores `MultiplicitySpec.control_column` and omits small-sample / ignored-text checklist notes
- **Severity:** `P2`
- **Location:** `crates/stats/src/anova/sheet/one_way/rm.rs:585-588,694-712` (`run_grouped_run_blocked_anova_sheet`)
- **Evidence:** Line 585 matches only `MultiplicityMethod::Dunnett { control_column }` to determine `ref_cond`, ignoring `anova_spec.multiplicity.effective_control_column()` (which also honors `MultiplicitySpec.control_column: Some(c)` for non-Dunnett methods). Additionally, unlike `run_rm_one_way_anova_sheet` (`rm.rs:540-542`) and `run_rm_one_way_reml` (`rm.rs:290-296`), it never calls `append_small_sample_note(&mut out.checklist, &[rb.n_runs], "runs")` or `append_ignored_text_checklist_and_footnote` when `non_numeric_cells > 0`.
- **Trigger / Impact:** Setting `multiplicity.control_column = Some(k)` with a non-Dunnett method silently computes within-run contrasts against column `0` instead of column `k`; small-run (`n_runs <= 5`) or text-containing grouped sheets omit the standard checklist and footnote diagnostics.
- **Suggested Fix:** Resolve `ref_cond` via `anova_spec.multiplicity.effective_control_column().and_then(|cc| indices.iter().position(|&idx| idx == cc)).unwrap_or(0)`, and call `append_small_sample_note(&mut out.checklist, &[rb.n_runs], "runs")` and `append_ignored_text_checklist_and_footnote` when `non_numeric_cells > 0`.

### CB-1259 — Disjoint `SplitRoots` breaks default `UserEquationLibrary` commands
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit/mod.rs:244-252` (`resolve_user_equation_library`), `crates/engine/src/services/equation_library.rs:249-265` (`UserEquationLibrary::load_store`)
- **Evidence:** When `dir` is omitted under `ExternalPathPolicy::SplitRoots(roots)`, `resolve_user_equation_library` selects `roots.write.first().or_else(|| roots.read.first())`. Both read (`list`/`get`) and write (`save`/`delete`) operations call `load_store()`, which enforces `self.path_policy.guard_for_read(raw)?` on `<base>/user_equations.json`.
- **Trigger / Impact:** Under disjoint `--automation-read-root` and `--automation-write-root`, `base` is the write root, so `fit.listUserEquations`, `fit.getUserEquation`, `fit.saveUserEquation`, and `fit.deleteUserEquation` all fail with `ErrorCode::PathEscape` inside `load_store()`.
- **Suggested Fix:** Use `roots.read.first()` for read-only equation commands and permit `load_store` during write-root store updates to read from a configured write root.

### CB-1260 — `skip_unix_cfg_item` over-skips non-Unix code on expression and match-arm `#[cfg(unix)]` attributes
- **Severity:** `P2`
- **Location:** `xtask/src/layers/test_hygiene.rs:217-253` (`skip_unix_cfg_item`)
- **Evidence:** `skip_unix_cfg_item` only terminates on a balanced `{ ... }` block or a top-level `;` and unconditionally skips any `#[...]` attribute at depth 0 (lines 221-229), ignoring top-level `,` and unmatched `}` (the `b'}'` arm requires `brace > 0`).
- **Trigger / Impact:** Idiomatic `#[cfg(unix)]` on a tail expression without `;` (e.g., `fn f(p: &Path) -> String { #[cfg(unix)] format!("{}/a", p.display()) #[cfg(not(unix))] format!("{}/b", p.display()) }`) or on a `match` arm skips past the sibling `#[cfg(not(unix))]`/`#[cfg(windows)]` branch and even past the enclosing `}` into following items, causing `path-format` false negatives in `cargo xtask layers`.
- **Suggested Fix:** Stop skipping at top-level `,`, stop before an unmatched `}` (returning `pos`), and stop consuming `#[...]` attributes once any non-attribute token of the annotated item has been seen.

### CB-1261 — Selective raster layer area-clamping rounds above `MAX_RASTER_PIXELS`
- **Severity:** `P2`
- **Location:** `crates/render/src/selective_layer.rs:99-111` (`layer_target_spec`)
- **Evidence:** `layer_target_spec` computes `max_area_scale = (max_pixels as f64 / (bounds_pt.width * bounds_pt.height)).sqrt()` and applies `.round()` independently to both `width_px` and `height_px` without a post-rounding pixel-budget reduction loop (unlike `crates/render/src/rasterizer/mod.rs:95`).
- **Trigger / Impact:** Any large/high-DPI selective raster layer where both rounded dimensions round upward (e.g., `bounds_pt = 2000 x 3000 pt`, `dpi = 600` -> `width_px = 6689`, `height_px = 10033` -> `67,110,737 > 67,108,864 = MAX_RASTER_PIXELS`) fails `renderer.render_scene` with `RenderError::InvalidTarget` instead of succeeding at the clamped resolution.
- **Suggested Fix:** Use `.floor()` when `eff_scale` is area-capped, or add the `while u64::from(width_px).saturating_mul(u64::from(height_px)) > max_pixels` reduction loop used in `crates/render/src/rasterizer/mod.rs:95`.

### CB-1262 — SVG `transparent_bg` stalls `layer_cursor` when a raster layer starts before `start_idx`
- **Severity:** `P2`
- **Location:** `crates/svg/src/writer/mod.rs:695-707` (`render_svg_core`)
- **Evidence:** `idx` starts at `start_idx` (`leading_full_bg_primitive_count(bg)`, `1` or `3` when `options.transparent_bg` is true) while `layer_cursor` starts at `0`, and raster layers only match on exact equality `idx == layer.primitive_start`. Meanwhile `effective_prim_count` (lines 681-682) already subtracted `rasterized_prim_count` from `scene.primitives.len()`.
- **Trigger / Impact:** If `resolved_layers` contains a layer with `primitive_start < start_idx` (e.g., `0..N`), `idx == layer.primitive_start` is never true, so `layer_cursor` stays at `0` for the entire loop — silently skipping all subsequent `ResolvedRasterLayer`s and emitting their primitives as raw vector elements (which can also bypass the `MAX_SVG_PRIMITIVES` pre-check and exceed `MAX_SVG_OUTPUT_BYTES`).
- **Suggested Fix:** Advance `layer_cursor` past any layers with `primitive_start < idx` before and during the loop (skipping or clipping layers that overlap the skipped background prefix).

### CB-1263 — `fit_polyline_to_cubics` collinear fast path collapses backtracking/overshooting polylines
- **Severity:** `P2`
- **Location:** `crates/chart/src/curve_geom.rs:671-681` (`fit_polyline_to_cubics`)
- **Evidence:** The straight-line fast path only checks perpendicular distance `((p.x - first.x) * dy - (p.y - first.y) * dx).abs() / span <= tol` to the infinite line through `first` and `last`, without checking segment bounds or arc length.
- **Trigger / Impact:** A collinear polyline that reverses direction or overshoots past `first`/`last` (e.g., `[(0,0), (100,0), (200,0), (50,0), (10,0)]`) has `max_dev == 0.0 <= tol` and is silently collapsed to `MoveTo((0,0)), LineTo((10,0))`, deleting the excursion.
- **Suggested Fix:** Require `total_len <= span + 2.0 * tol` (or verify monotonic projection `0.0 <= dot(p - first, last - first) <= span * span` along the segment) before taking the fast path.

### CB-1264 — `discover_referenced_rs` miscomputes `base_mod_dir` for `src/bin/<name>.rs` roots and ignores `#[cfg_attr(..., path = "...")]`
- **Severity:** `P3`
- **Location:** `xtask/src/layers/test_hygiene.rs:296-300` (`discover_referenced_rs`), `xtask/src/layers/test_hygiene.rs:387-394` (`parse_path_attr`)
- **Evidence:** `check_unreached_src_rs` (line 267) treats `src/bin/<name>.rs` as a crate root, but `discover_referenced_rs` (line 296) only sets `base_mod_dir = file_dir` for `lib.rs`/`main.rs`/`mod.rs`, computing `src/bin/<name>` instead of `src/bin`. Separately, `parse_path_attr` only handles bare `#[path = "..."]` with a single `Option<String>`, missing `#[cfg_attr(..., path = "...")]`.
- **Trigger / Impact:** A `src/bin/tool.rs` declaring `mod helper;` backed by `src/bin/helper/mod.rs`, or a platform-dispatched `#[cfg_attr(unix, path = "a.rs")] #[cfg_attr(windows, path = "b.rs")] mod os;`, triggers false-positive `unreached-rs` failures in `cargo xtask layers`.
- **Suggested Fix:** Treat `file_dir.ends_with("/src/bin")` (or crate roots passed from `check_unreached_src_rs`) as using `file_dir` for `base_mod_dir`, and collect a `Vec<String>` of pending paths from both `#[path = "..."]` and `#[cfg_attr(..., path = "...")]`.

### CB-1265 — MCP 2026-07-28 `shutdown` response omits `resultType: "complete"`
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/mod.rs:500-503` (`dispatch_method`)
- **Evidence:** `ping` (line 485) and all normal methods (line 526) pass through `stamp_v2_result_type(..., use_v2_result_envelope)`, whereas `method == "shutdown"` returns `JsonRpcResponse::ok(id, json!({}))` directly without stamping `resultType`.
- **Trigger / Impact:** MCP 2026-07-28 clients calling `shutdown` receive `{}` instead of `{"resultType": "complete"}`.
- **Suggested Fix:** Wrap the `shutdown` response with `stamp_v2_result_type(JsonRpcResponse::ok(id, json!({})), use_v2_result_envelope)`.

### CB-1266 — Startup stale hang-report rotation treats a live peer instance's active report as a prior force-killed hang
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/hang_watch.rs:454-489` (`inspect_and_rotate_stale_hang_reports`)
- **Evidence:** On startup, `inspect_and_rotate_stale_hang_reports` scans `<data_dir>/logs/` for any `hang-report-<pid>.txt` with `pid != current_pid`, without checking whether that peer PID is alive or holds a lockfile, and immediately renames/rotates it into `hang-report.1.txt` and emits a prior-session hang warning.
- **Trigger / Impact:** Launching a second CurveBook instance (e.g., via `--new-instance`, `--present-mode`, or `--frame-latency`) while another live instance is experiencing a transient >3 s stall steals/rotates the live peer's active hang report and shows a false prior-session hang warning.
- **Suggested Fix:** Guard active hang reports with a non-blocking per-PID advisory lock (like `gpu-startup-state.lock`) or verify the peer PID is no longer alive before rotating its report.

### CB-1267 — `floor_cluster` splits `\r\n` and ZWJ grapheme clusters
- **Severity:** `P3`
- **Location:** `crates/text/src/edit/cursor.rs:38-53` (`floor_cluster`)
- **Evidence:** `floor_cluster` only steps backward while `is_cluster_extender(ch)` is true, unlike `prev_cluster` (lines 70-77) and `next_cluster` (lines 97-105), which treat `\r\n` and ZWJ-joined bases as single clusters.
- **Trigger / Impact:** `floor_cluster("\r\n", 1)` returns `1` and `floor_cluster("a\u{200D}b", 4)` returns `4`, allowing `ClusterCursor::new`, `move_word_left`, and `move_word_right` to land mid-cluster.
- **Suggested Fix:** Step backward in `floor_cluster` when positioned at `'\n'` preceded by `'\r'`, or when preceded by `'\u{200D}'`, matching `prev_cluster`.

### CB-1268 — Continuous colorbar final gradient strip overflows `grad_rect.bottom()` by `0.5 pt`
- **Severity:** `P3`
- **Location:** `crates/chart/src/scales/colorbar.rs:222-233` (`draw_colorbar`)
- **Evidence:** Every strip in `0..COLORBAR_STEPS` uses height `step_h + 0.5`, unlike the `color_bins` branch at line 204 which clamps the final band to `(grad_rect.bottom() - y).max(0.5)`.
- **Trigger / Impact:** On the final strip (`i = 47`), the full-width fill rectangle extends `0.5 pt` past `grad_rect.bottom()`, bleeding outside the bottom border (and outside the corners of the `lowclip` triangle cap if present).
- **Suggested Fix:** Clamp the last strip's height to `(grad_rect.bottom() - y).max(0.5)`, matching line 204.

#### Pass 2 — Hardening and robustness

### CB-1269 — Symlink TOCTOU window in embedded preview file extractor
- **Severity:** `P2`
- **Location:** `crates/format/src/thumbnail.rs:294-301` (`extract_embedded_preview_png_file_with_limits`), `crates/platform/src/fs/read.rs:85-95` (`open_regular_file_bounded`)
- **Evidence:** `extract_embedded_preview_png_file_with_limits` validates the path with `validate_regular_input_file` (`std::fs::symlink_metadata`), then calls `ZipFileIndex::open_path_with_options` -> `open_regular_file_bounded`, which re-opens the path via `std::fs::metadata` and `open_nonblocking_regular_file` (uses `O_NONBLOCK` without `O_NOFOLLOW`).
- **Trigger / Impact:** Swapping the target file for a symlink between `symlink_metadata` and `open(2)` in an untrusted directory (the OS thumbnailer use case) bypasses the symlink check and reads the symlink target.
- **Suggested Fix:** Add an `O_NOFOLLOW` / reparse-point-safe `open_regular_file_bounded_no_follow` in `curvebook-platform` and open once into `ZipFileIndex`.

### CB-1270 — `check_test_hygiene_cached` and `check_unreached_src_rs` fail open on unreadable `.rs` files
- **Severity:** `P2`
- **Location:** `xtask/src/layers/test_hygiene.rs:40-42` (`check_test_hygiene_cached`), `xtask/src/layers/test_hygiene.rs:277-279` (`check_unreached_src_rs`)
- **Evidence:** When `cache.get_mut(root, rel)` returns `None` (I/O error or invalid UTF-8), both functions silently `continue` without emitting an `io-error` violation, unlike `hygiene.rs:56-58` and `lint_policy.rs:355-358`. Because `hygiene.rs:42-49` and `lint_policy.rs:350-354` skip `crates/*/tests/**`, `apps/*/tests/**`, `tools/*/tests/**`, and `xtask/tests/**`, unreadable test files produce zero violations across `cargo xtask layers`.
- **Trigger / Impact:** An unreadable (`chmod 000`) or non-UTF-8 integration test file under `crates/*/tests/` silently bypasses `ignore-without-reason` and `path-format` with exit code 0.
- **Suggested Fix:** Emit `push_hyg(violations, rel, 1, "io-error", "unreadable source file")` when `cache.get_mut(root, rel)` returns `None` in `check_test_hygiene_cached` and `check_unreached_src_rs`.

### CB-1271 — Unbounded nested GSUB feature/lookup/subtable loops allow CPU DoS on crafted fonts
- **Severity:** `P2`
- **Location:** `crates/text/src/opentype.rs:119-167` (`substitute_single_in_gsub`, `apply_lookup`)
- **Evidence:** `substitute_single_in_gsub` iterates all `feature_list.feature_records()`, all `feat.lookup_list_indices()`, and (via `apply_lookup`) all `subtables()` with no iteration cap or visited-lookup deduplication.
- **Trigger / Impact:** Because SFNT offsets can alias, a crafted ~256 KB GSUB table can define 65,535 matching `FeatureRecord`s pointing to one `Feature` with 65,535 `lookup_list_indices` pointing to one `Lookup` with 65,535 subtables, causing up to `65535^3` iterations per character in `substitute_single` / `resolve_script_run` / `substitute_tabular_numerals`.
- **Suggested Fix:** Enforce a hard step budget (e.g., `MAX_GSUB_PROBE_STEPS = 4096`) across the feature/lookup/subtable traversal and return `None` when exceeded.

### CB-1272 — `AxisScale::{Symlog10, Asinh}::inverse` overflows intermediate `exp_m1`/`sinh` on valid `transform` outputs
- **Severity:** `P3`
- **Location:** `crates/math/src/lib.rs:352-376` (`AxisScale::inverse`)
- **Evidence:** `AxisScale::transform` (`crates/math/src/lib.rs:287-313`) guards large `|u| / linthresh` and `|u| / scale` ratios with log-space branches (`abs_u.log10() - linthresh.log10()` and `LN_2 + abs_u.ln() - scale.ln()`), returning finite `Some(t)` for e.g. `linthresh = 1e-200`, `u = 1e200` (`t = 400.0`). In `inverse`, however, `Symlog10` computes `(abs_t * LN_10).exp_m1()` and `Asinh` computes `t.abs().sinh()` before multiplying by `linthresh`/`scale`, overflowing to `+Inf` and returning `None` even though the true inverse `1e200` is well within `f64::MAX`.
- **Trigger / Impact:** `scale.inverse(scale.transform(u).unwrap())` returns `None` for valid finite `u` and small positive `linthresh`/`scale` whenever `|u| / scale > f64::MAX` (e.g., `linthresh = 1e-200, u = 1e200`).
- **Suggested Fix:** In `Symlog10::inverse`, when `!ex.is_finite()` (or `ln_arg > 700.0`), compute `(ln_arg + linthresh.ln()).exp()`; in `Asinh::inverse`, when `abs_t > 700.0`, compute `(abs_t - std::f64::consts::LN_2 + scale.ln()).exp()`.

### CB-1273 — `delta_e2000` overflows to `NaN` for large finite CIE Lab chroma inputs (`C > ~1.09e44`)
- **Severity:** `P3`
- **Location:** `crates/testkit/src/render_parity.rs:131-132,186-187` (`delta_e2000`)
- **Evidence:** `c_bar_ab.powi(7)` and `c_bar_prime.powi(7)` overflow to `f64::INFINITY` for `C > ~1.09e44`, making `c7 / (c7 + POW_25_7)` evaluate to `inf / inf = NaN`, contradicting the doc contract (line 118) that `NaN` is returned only for non-finite inputs.
- **Trigger / Impact:** `delta_e2000([50.0, 1e50, 0.0], [50.0, 1e50, 0.0])` returns `NaN` instead of `0.0` (does not affect `compare_rgba8_renders` on `u8` sRGB inputs where `C* < 200`).
- **Suggested Fix:** When `c > 25.0`, compute `1.0 / (1.0 + (25.0 / c).powi(7))` instead of `c.powi(7) / (c.powi(7) + POW_25_7)`.

### CB-1274 — `EquivalenceSpec::reason` is unbounded in `AnalysisSpec::validate_structural`
- **Severity:** `P3`
- **Location:** `crates/doc/src/analysis/biostats.rs:425-427` (`EquivalenceSpec`), `crates/doc/src/analysis.rs:749-760` (`AnalysisSpec::validate_structural`)
- **Evidence:** Unlike `custom_title`, `experimental_unit`, and `target_estimand` (validated with `validate_title` / `MAX_TITLE_BYTES`), the newly added `EquivalenceSpec::reason: Option<String>` is never length-checked in `AnalysisSpec::validate_structural` or `validate_two_group_spec_semantics` (`crates/engine/src/cmd/analysis/compare_groups.rs:100-110`).
- **Trigger / Impact:** Hostile `.curvebook` archives or MCP payloads can embed arbitrarily large strings in `equivalence.reason`, bypassing metadata length bounds.
- **Suggested Fix:** Validate `eq.reason` length in `AnalysisSpec::validate_structural` and `validate_two_group_spec_semantics`.

### CB-1275 — Tight 100% CPU busy-spin on persistent `accept_stream()` errors in single-instance loopback listener
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/single_instance.rs:274-285` (`PrimaryInstanceGuard::start_with_handler`)
- **Evidence:** The `curvebook-single-instance` thread loops on `let Ok(stream) = listener.accept_stream() else { continue; };` (where `accept_stream` directly calls `TcpListener::accept`) with no backoff sleep or fatal-error exit.
- **Trigger / Impact:** Under file-descriptor exhaustion (`EMFILE`/`ENFILE`) or a closed/invalid listener socket error, `accept()` returns `Err` immediately on every iteration, pinning a CPU core at 100% until process exit.
- **Suggested Fix:** On `Err(err)`, sleep briefly (e.g., `50-100 ms`) for transient errors (`Interrupted`, `WouldBlock`, resource limits) and break out of the loop on non-recoverable socket errors.

### Delta sweep `6d4cb7fa..8bef31c5`

_6 verified findings (`CB-1276`–`CB-1281`; 0 `P0`, 1 `P1`, 3 `P2`, 2 `P3`)._

#### Pass 1 — Bugs and unintended behaviour

### CB-1276 — Multi-select `RequestDeleteSheets` passes `cascade: false` on reduced `plan.roots`, breaking parent+dependent deletion and silently skipping paired Info sheets
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors.rs:347-379` (`apply_single_ui_intent` — `UiIntent::RequestDeleteSheets`), `crates/ui-egui/src/egui_shell/portfolio_gallery/mod.rs:179-196` (`trigger_gallery_delete`)
- **Evidence:** `build_delete_confirm_state` (`crates/ui-egui/src/egui_shell/leading_dock/context_menu.rs:115-155`) calls `preview_sheet_delete_plan(doc, targets)` (`crates/engine/src/cmd/sheet/create_delete.rs:895-955`), which collapses any selected dependent into its selected parent's root (`plan.roots` omits selected children on the assumption that `cascade: true` will delete them) and omits all selected sheets from `plan.deleted_dependents` (line 947: `!seen_targets.contains(id)`). When a user multi-selects a parent sheet together with all of its dependents (e.g., Data `D1` + Graph `G1`, or `D1` + paired Info `I1`), `confirm.dependents` and `confirm.affected_surviving` are both empty while `confirm.sheet_ids` (`plan.roots`) contains only `[D1]`. `UiIntent::RequestDeleteSheets` (`executors.rs:355-366`) then enters the immediate leaf-delete branch and runs `sheet.delete` with `"cascade": false` on `confirm.sheet_ids` (`[D1]` only). Separately, `trigger_gallery_delete` (`portfolio_gallery/mod.rs:191-195`) forwards `confirm.sheet_id` / `confirm.sheet_ids` (`plan.roots`) instead of `targets`.
- **Trigger / Impact:** (a) Multi-selecting a Data sheet and its Graph/Result sheet in the Navigator and deleting fails with `ErrorCode::Conflict` (`has_live_dependents` rejects `cascade: false` on `D1` while `G1` is still live). (b) Multi-selecting a Data sheet and its paired Info sheet (with no Graph/Result) deletes only `D1` and silently leaves `I1` behind while displaying `"Deleted 2 sheets."`. (c) In Portfolio Gallery, `trigger_gallery_delete` re-runs `build_delete_confirm_state` on the reduced `plan.roots`, popping a redundant confirmation modal for dependents the user already selected.
- **Suggested Fix:** In `RequestDeleteSheets`, pass `"cascade": true` when `confirm.dependents.is_empty() && confirm.affected_surviving.is_empty()` (since `preview_sheet_delete_plan` has already verified every cascaded sheet is in the user's selection and constructed `plan.roots` for `cascade: true`), or restrict non-cascading leaf deletion to `plan.deleted_sheets.len() == plan.roots.len()`. In `trigger_gallery_delete`, forward `targets` (or `confirm.selected_targets`) instead of the reduced `confirm.sheet_ids`.

### CB-1277 — `skip_contiguous_blanks` silently drops literal-text rows (`"Na"`, `"NA"`, `"N/A"`, `"nan"`) before `reparse_target_literal_text_columns` runs
- **Severity:** `P2`
- **Location:** `crates/transform/src/import.rs:185-187,216-223,1120-1145` (`apply_import_link_pipeline`, `collapse_contiguous_blank_rows_with_headers`)
- **Evidence:** Stage 1 (`extract_stage1`) parses delimited fields under `CellParseMode::Numeric`, converting missing-sentinel tokens (`"Na"`, `"NA"`, `"N/A"`, `"nan"`) into `Cell::empty()`. Stage 3 then calls `collapse_contiguous_blank_rows_with_headers(shaped, &mut row_headers, &mut shaped_raw)` at line 186—checking `row.iter().all(Cell::is_empty)` at line 1130—before `reparse_target_literal_text_columns` runs at line 216.
- **Trigger / Impact:** Pasting or importing delimited text into a `MultipleVariables` `Categorical`/`Label` column with `skip_contiguous_blanks: true` where a single-column paste (or a row whose other columns are blank) has a blank row followed by `"Na"`/`"NA"`, or two consecutive `"Na"`/`"NA"` rows, treats those literal-text rows as contiguous blanks and silently drops them instead of preserving them verbatim.
- **Suggested Fix:** When `shaped_raw` is non-empty and the target is a `MultipleVariables` sheet, treat a row as blank in `collapse_contiguous_blank_rows_with_headers` only when its raw fields in `LiteralText` destination columns are also whitespace-empty, or run `reparse_target_literal_text_columns` before blank-row collapsing when `!transpose && reshape.is_none()`.

### CB-1278 — `finalize_categorical_mixed` double-counts mixed numeric cells in `ColumnProfile::valid_count`
- **Severity:** `P3`
- **Location:** `crates/doc/src/profile.rs:164-167,200-202,216-220` (`accumulate_cell`, `finalize_categorical_mixed`)
- **Evidence:** In `accumulate_cell`, `ColumnProfileKind::Categorical` increments `profile.valid_count` for both `CellValue::Number` (line 166) and `CellValue::Text` (line 201). When both are present, `finalize_categorical_mixed` sets `profile.mixed_type_count = profile.numeric_count` (line 218) without subtracting `profile.numeric_count` from `profile.valid_count`.
- **Trigger / Impact:** For a `Categorical` column containing both text and numeric cells (e.g., `["Ctrl", "Treat", 1.0, 2.0]`), `ColumnProfile` reports `valid_count = 4`, `mixed_type_count = 2`, `total_slots = 4` (`valid_count + mixed_type_count > total_slots`), contradicting the doc comment on `valid_count` and disagreeing with `Numeric`/`Label` profiles where mixed-type cells are excluded from `valid_count`.
- **Suggested Fix:** In `finalize_categorical_mixed`, also subtract `profile.numeric_count` from `profile.valid_count` via `profile.valid_count = profile.valid_count.saturating_sub(profile.numeric_count);`.

### CB-1279 — `ColumnProfileCache::x_column_profile` lacks X-subcolumn bounds check and fabricates default profiles
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/column_profile.rs:88-123,137-140` (`ColumnProfileCache::ensure_visible_columns`, `ColumnProfileCache::x_column_profile`)
- **Evidence:** Unlike `data_column_profile` (lines 127-130, which returns `None` when `col >= ds.archetype.column_count()`), `x_column_profile` passes `subcol.saturating_add(1)` directly to `ensure_visible_columns`, which loops `0..vis_x_count` and inserts `profile_x_column(ds, used_rows, sx).unwrap_or_default()` into `entry.x_columns`.
- **Trigger / Impact:** Calling `x_column_profile` with an out-of-bounds `subcol` (e.g., a stale X-subcolumn selection after switching an XY sheet from `XColumnMode::ErrorBar` to `Numbers`, or on a non-XY/Survival sheet) returns a fabricated `Some(ColumnProfile::default())` instead of `None` and populates `0..=subcol` bogus entries in `x_columns`.
- **Suggested Fix:** Compute `x_count` (`xy.x_mode.subcolumn_count()` for `Xy`, `1` for `Survival`, `0` otherwise — matching `profiles_for_sheet` at lines 145-149), return `None` in `x_column_profile` when `subcol >= x_count`, and clamp `vis_x_count` to `x_count` (and `vis_data_cols.end` to `ds.archetype.column_count()`) in `ensure_visible_columns`.

#### Pass 2 — Hardening and robustness

### CB-1280 — Shared world-writable `/tmp/cb-slot-*` lock files and `CARGO_TARGET_DIR` lack per-user isolation and symlink guards
- **Severity:** `P2`
- **Location:** `xtask/src/slot_lock.rs:81-108` (`default_slot_root`, `slot_lock_path`, `slot_target_dir`, `open_lock_file`), `xtask/src/ci_quick.rs:81-98` (`run`)
- **Evidence:** On Unix (`cfg(unix)`), `default_slot_root()` hardcodes `PathBuf::from("/tmp")` (a world-writable sticky directory), and `slot_lock_path` / `slot_target_dir` use fixed predictable names (`/tmp/cb-slot-1.lock`..`3.lock` and `/tmp/cb-slot-1`..`3`) with no per-user `0o700` subdirectory, no UID/mode verification, and no `O_NOFOLLOW` in `open_lock_file`. `ci_quick::run` then passes `/tmp/cb-slot-<k>` as `CARGO_TARGET_DIR` to `cargo clippy` / `cargo test`, which execute compiled build scripts, proc-macros, and test binaries from that path.
- **Trigger / Impact:** On any multi-user Unix host, another local user can pre-create `/tmp/cb-slot-1.lock`..`3.lock` with mode `0600` (causing `PermissionDenied`) or hold advisory locks on them (blocking `cargo xtask ci quick` indefinitely), or pre-create a writable `/tmp/cb-slot-1` directory to tamper with build scripts, proc-macros, or test binaries executed under the victim's UID.
- **Suggested Fix:** Scope Unix build slots to a per-user private `0o700` directory (e.g., `$XDG_RUNTIME_DIR/curvebook-slots` when set, else `/tmp/cb-slots-<uid>` created with `0o700` and verified via `symlink_metadata()` to be a non-symlink directory owned by the current UID with mode `0o700`), and reject symlinks when opening lock files (`O_NOFOLLOW` / `symlink_metadata`).

### CB-1281 — Welcome Hub recent-project probe uses ambient `std::fs::symlink_metadata` + `std::fs::read` (symlink/FIFO TOCTOU and unbounded read)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/welcome_hub/recent_summary.rs:187-196,297-303` (`stat_fingerprint`, `probe_recent_project_summary`)
- **Evidence:** `stat_fingerprint` checks `std::fs::symlink_metadata(path)` for `!ft.is_symlink() && ft.is_file()` and records `fp.byte_len`, then `probe_recent_project_summary` checks `fp.byte_len <= MAX_RECENT_ARCHIVE_PROBE_BYTES` (`16 MiB`) and calls bare `std::fs::read(path)` (line 298) — unlike `probe_unpacked_dir` directly below it (lines 315-331), which uses `ConfinedDir::read_regular_file_bytes`. Even when `ExternalPathPolicy::Workdir` or `SplitRoots` is active (`resolve_readable_path`, lines 174-185), the resolved `PathBuf` is opened via ambient `std::fs::read`.
- **Trigger / Impact:** If a recent `.curvebook`/`.cbtemplate` path is replaced with a symlink, FIFO, or >16 MiB file between `stat_fingerprint` and `std::fs::read`, the UI thread can follow an escaped symlink, block indefinitely on a FIFO, or allocate unbounded memory bypassing `MAX_RECENT_ARCHIVE_PROBE_BYTES`.
- **Suggested Fix:** Replace `std::fs::read(path)` with `curvebook_platform::fs::read_regular_file_bytes_no_symlink_if_exists(path, MAX_RECENT_ARCHIVE_PROBE_BYTES as usize)` (or open through `WorkdirGuard`/`ConfinedDir` when a path policy is active) so regular-file/no-symlink validation and the `16 MiB` byte cap are enforced on the open file handle.

### Passes 3 & 4 — Performance, simplification, and maintainability (`v0.1.0-beta.5..8bef31c5`)

_19 verified findings (`CB-1282`–`CB-1300`; 0 `P0`, 0 `P1`, 10 `P2`, 9 `P3`)._

#### Pass 3 — Performance

### CB-1282 — `FingerprintHasher::write_json` serializes entire data tables to heap-allocated JSON `Vec<u8>` buffers on every DAG recalculation
- **Severity:** `P2`
- **Location:** `crates/engine/src/dag/fingerprint.rs:111-115,149,189,196,212,240,245` (`FingerprintHasher::write_json`, `hash_selected_columns`, `hash_source_table`)
- **Evidence:** `write_json` calls `serde_json::to_vec(value)` to serialize `x_cells`, `data_sets`, individual `DataSetColumn`s, and entire `MultipleVariables`/`Nested`/`Survival`/`Contingency`/`PartsOfWhole` `TableArchetype`s into temporary heap-allocated JSON `Vec<u8>` buffers solely to hash their bytes into FNV-1a and immediately drop them.
- **Trigger / Impact:** On large tables (50k–1M cells) with downstream analyses, every cell edit (`table.setCell`) or `project.recalculate` formats every `f64` to ASCII decimal and allocates multi-megabyte JSON buffers per downstream `ResultSheet`, adding latency and allocator churn on the edit-recalc hot path that early-cutoff caching is intended to accelerate.
- **Suggested Fix:** Hash `Cell`, `DataSetColumn`, and `TableArchetype` cell buffers directly into `FingerprintHasher` using binary tags and `f64::to_bits()`, and implement `std::io::Write` on `FingerprintHasher` so small spec/metadata structs stream via `serde_json::to_writer(&mut hasher, value)` without intermediate `Vec<u8>` allocations.

### CB-1283 — `apply_kv_se_pairing` recomputes `kv_row_matches_group` inside the `0..num_cols` loop on every `ResultTabSeContext::from_tab` call
- **Severity:** `P2`
- **Location:** `crates/doc/src/result/rounding.rs:68,291-321` (`ResultTabSeContext::from_tab`, `apply_kv_se_pairing`)
- **Evidence:** `apply_kv_se_pairing` nests `for &(se_row_idx, group) in &se_rows` -> `for c_idx in 0..num_cols` -> `for (r_idx, lbl) in tab.row_labels.iter().enumerate()` and calls `kv_row_matches_group(lbl, group)` (allocating `label.trim().to_ascii_lowercase()`) inside the innermost loop even though row-label matching does not depend on `c_idx`. `ResultTabSeContext` also allocates `Vec<Vec<Option<usize>>>` (one heap allocation per row) rather than a flat `Vec<Option<usize>>`.
- **Trigger / Impact:** On wide key-value summary tabs (e.g., 100 columns × 30 rows × 2 SE rows), each `ResultTabSeContext::from_tab` call performs `O(se_rows * num_cols * num_rows)` (~6,000) redundant `String` allocations instead of `O(se_rows * num_rows)` (~60).
- **Suggested Fix:** Precompute matching row indices for each `(se_row_idx, group)` once outside `for c_idx in 0..num_cols` (lowercasing each row label once), and store `decimals` as a flat `Vec<Option<usize>>` indexed by `row * num_cols + col`.

### CB-1284 — Unnecessary retention and deep-cloning of `raw_fields` across delimited import Stages 2–3
- **Severity:** `P2`
- **Location:** `crates/transform/src/import.rs:173-223,691-696,1075-1085,1139-1141` (`apply_import_link_pipeline`, `apply_stage2_filter`, `transpose_raw_fields`, `collapse_contiguous_blank_rows_with_headers`)
- **Evidence:** After `row_match` in Stage 2, `raw_fields: Vec<Vec<(String, bool)>>` is only read by `reparse_target_literal_text_columns` (lines 1095-1117), which immediately returns unless `placement.mode != AppendColumns`, `target.archetype` is `TableArchetype::MultipleVariables`, and at least one destination column has `CellParseMode::LiteralText`. Yet `apply_import_link_pipeline` retains `raw_fields` unconditionally for every delimited import and deep-clones every `String` cell in `row_match` (line 691), `collapse_contiguous_blank_rows_with_headers` (line 1140), and `transpose_raw_fields` (line 1080) instead of moving by value.
- **Trigger / Impact:** Importing a large CSV/TSV (e.g., 50k × 20 = 1M cells) with `row_match`, `skip_contiguous_blanks`, or `transpose` into any `Column`/`XY`/`Grouped` sheet (or `MultipleVariables` sheet without `LiteralText` columns) allocates and clones millions of heap `String`s only to discard them; even with `LiteralText` columns, cloning instead of moving performs 1–3× avoidable full-grid `String` copies.
- **Suggested Fix:** Compute `needs_literal_reparse` upfront (`placement.mode != AppendColumns` and `target` is `MultipleVariables` with any `LiteralText` column), skip retaining `raw_fields` when neither `filter.row_match` nor `needs_literal_reparse` is active (or drop it right after `row_match`), and move rows/strings by value in `row_match`, `collapse_contiguous_blank_rows_with_headers`, and `transpose_raw_fields`.

### CB-1285 — `windows-paths.yml` runs uncached cold Windows builds on draft and stacked PRs
- **Severity:** `P2`
- **Location:** `.github/workflows/windows-paths.yml:5-38` (`on.pull_request`, `jobs.windows-paths`)
- **Evidence:** Unlike other PR workflows (`ci.yml`, `export-parity.yml`, `flatpak.yml`, `packaging-lint.yml`, `windows-store.yml`), `windows-paths.yml` omits `branches: [main]`, `types: [opened, synchronize, reopened, ready_for_review]`, and `if: github.event_name != 'pull_request' || github.event.pull_request.draft == false`, and has no Rust build cache while triggering on high-churn paths (`crates/engine/src/**`, `crates/format/src/**`, `Cargo.toml`, `Cargo.lock`).
- **Trigger / Impact:** Every push to a draft PR or stacked feature-branch PR touching `crates/engine/src/**` or `crates/format/src/**` triggers a cold-compile `windows-latest` job (30-minute timeout budget, compiling `curvebook-engine` + `core_suite` from scratch), wasting Windows runner minutes.
- **Suggested Fix:** Add `branches: [main]` and `types: [opened, synchronize, reopened, ready_for_review]` under `on.pull_request`, and `if: github.event_name != 'pull_request' || github.event.pull_request.draft == false` on `jobs.windows-paths`.

### CB-1286 — Per-frame full-table `ResultTabSeContext::from_tab` `O(R × C)` allocation defeats virtualized results table rendering
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/results_view/table_paint.rs:866,1033` (`render_result_tab_table`, `render_focused_cell_full_value_readout`), `crates/ui-egui/src/egui_shell/results_view/table_layout.rs:299` (`compute_result_table_column_widths`)
- **Evidence:** `ResultTabSeContext::from_tab(tab)` (`crates/doc/src/result/rounding.rs:53-93`) allocates a full `num_rows × num_cols` matrix and scans every row and column of `tab`. `render_result_tab_table` calls it unconditionally on every frame right before its virtualized slice `visible_rows.rows()[start_d..end_d]` (line 866), and `render_focused_cell_full_value_readout` calls it a second time on every frame (line 1033) solely to look up a single cell `(*r_idx, *c_idx)`.
- **Trigger / Impact:** Viewing, hovering, or scrolling any large multi-row result sheet (e.g., multiple-row *t*-tests, ROC tables, Kaplan–Meier survival tables, residuals) allocates and scans `O(R × C)` cells twice per egui frame on the UI thread.
- **Suggested Fix:** Cache `Arc<ResultTabSeContext>` in `ctx.data` keyed by `(sheet_id, tab_index, mutation_seq)` alongside `cached_result_visible_rows`, and pass `&ResultTabSeContext` into `render_focused_cell_full_value_readout` and `compute_result_table_column_widths`.

### CB-1287 — Welcome Hub recent-project cards run synchronous ZIP/JSON/PNG disk I/O (up to 6 × 16 MiB) on the UI thread
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/welcome_hub/recent_summary.rs:91-129,288-351` (`RecentSummaryCache::get_or_probe`, `probe_recent_project_summary`), `crates/ui-egui/src/egui_shell/welcome_hub/hero_recent.rs:342-350` (`render_recent_items_section`)
- **Evidence:** On the first Welcome Hub frame (and whenever `cache_epoch` advances after a mutation/open), `render_recent_items_section` synchronously calls `resolve_recent_card_data` for up to 6 recent paths on the UI thread. Each miss reads up to `16 MiB` (`MAX_RECENT_ARCHIVE_PROBE_BYTES`), parses the ZIP central directory, decompresses and JSON-parses up to `8 MiB` `document.json`, extracts `preview.png`, and decodes RGBA pixels.
- **Trigger / Impact:** With 6 multi-MiB `.curvebook` archives on a cold-cache or network filesystem, opening the Welcome Hub blocks the UI thread during frame render, risking visible hitches or a 3 s `HangWatchdog` stall.
- **Suggested Fix:** Offload `probe_recent_project_summary` to a bounded background worker thread, rendering placeholder metadata until each path finishes and calling `ctx.request_repaint()` on completion.

### CB-1288 — Background command offload deep-clones the entire `Session` (including `undo_stack` and `redo_stack`) synchronously on the UI thread
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window/background_task.rs:256` (`CurveBookNativeApp::spawn_background_command`)
- **Evidence:** `let mut worker_session = win.app().session().clone();` deep-clones `Session` (`crates/engine/src/lib.rs:143-155`), including `undo_stack: VecDeque<UndoEntry>` and `redo_stack: Vec<UndoEntry>`, synchronously on the UI thread before spawning `"curvebook-worker"`.
- **Trigger / Impact:** In sessions with deep undo histories, every offloaded `analysis.run` / `fit.*` / `stats.*` / `project.recalculate` / `table.import*` command pays an `O(undo_depth)` deep clone on the UI thread before background execution begins.
- **Suggested Fix:** Clone only the active `ProjectDocument` (or construct a history-free worker `Session` and push a single undo entry onto the live `Session` on commit) instead of cloning `undo_stack` and `redo_stack`.

### CB-1289 — Per-frame full-buffer RGBA hashing on `MipCache::resolve` cache hits
- **Severity:** `P2`
- **Location:** `crates/render/src/rasterizer/mipmap.rs:171-195,224-228` (`hash_raster_image`, `MipCache::resolve`)
- **Evidence:** On every `render_scene_viewport` frame (`image_mips: true` by default), `draw_raster_image` calls `MipCache::resolve`, which computes a byte-by-byte FNV-1a hash over the entire `prim.rgba` buffer (`hash_raster_image`, up to 16–64 MiB for 2048²–4096² images) before checking whether the mip level is already cached.
- **Trigger / Impact:** Panning or zooming a canvas with an embedded high-resolution raster image hashes tens of megabytes on the CPU every frame solely to compute a cache lookup key, eroding viewport frame-budget gains.
- **Suggested Fix:** Key `MipCache` on a precomputed content hash stored on `SceneRasterImage` (or its `Arc<[u8]>` / content-addressed `asset_id`) so mipmap cache hits are `O(1)`.

### CB-1290 — Per-path and per-segment heap allocations in thin-stroke pre-flattening
- **Severity:** `P2`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs:1248-1252` (`draw_path`), `crates/render/src/rasterizer/thin_stroke.rs:55,81` (`flatten_quad_into`, `flatten_cubic_into`)
- **Evidence:** `draw_path` allocates a new `BezPath::new()` (`flat_bez`) for every stroked thin curved path (`<= 1.25 px`) instead of reusing a scratch `BezPath` on `SceneRenderer`, and both `flatten_quad_into` and `flatten_cubic_into` heap-allocate `Vec::with_capacity(MAX_SUBDIV_DEPTH + 1)` (= 10) for every quadratic/cubic segment.
- **Trigger / Impact:** Rendering multi-series cubic-fitted regression overlays, splines, or violin contours at `<= 1.25 px` incurs one `BezPath` allocation per curve plus one `Vec` allocation per curve segment on every frame.
- **Suggested Fix:** Add a reusable `scratch_flat_bez: BezPath` to `SceneRenderer`, and replace the bounded `Vec` stacks in `flatten_quad_into` and `flatten_cubic_into` with fixed-size stack arrays (`[_; MAX_SUBDIV_DEPTH as usize + 1]` + `len: usize`).

### CB-1291 — Quadratic `O(M × N)` tolerance verification scan in `fit_polyline_to_cubics`
- **Severity:** `P2`
- **Location:** `crates/chart/src/curve_geom.rs:542-602` (`sample_exceeds_poly_limit`, `fitted_path_exceeds_tolerance`)
- **Evidence:** For every fitted cubic/quadratic segment, `fitted_path_exceeds_tolerance` evaluates 15 interior samples and calls `sample_exceeds_poly_limit`, which linearly scans all `poly.len() - 1` input polyline segments (`15 × fitted_cmds × poly.len()`, up to 3,000,000 point-to-segment distance checks before the `200_000` product cap disables verification).
- **Trigger / Impact:** Dense regression overlays and KDE violin contours pay a quadratic verification pass during scene compilation, and curves exceeding `fitted_cmds * poly.len() > 200_000` silently skip tolerance verification.
- **Suggested Fix:** Track a monotonic advancing window along `poly` (matching `kurbo::fit_to_bezpath`'s monotonic chord parameter) or compare samples against `PiecewiseLinearCurve::eval_on_segment` in `O(M + N)`.

### CB-1292 — `BuildSlotGuard::acquire_in` head-of-line blocks on slot 1 even when slots `2..=N` become free
- **Severity:** `P3`
- **Location:** `xtask/src/slot_lock.rs:45-64` (`BuildSlotGuard::acquire_in`)
- **Evidence:** After a single `try_lock()` sweep over `1..=slot_count`, if all slots are busy, `acquire_in` unconditionally blocks on `slot1_lock.lock()` (lines 59-63).
- **Trigger / Impact:** When 4+ concurrent `cargo xtask ci quick` runs contend on the 3 default slots and slot 1 holds a long run while slots 2 and 3 finish quickly, waiting runs remain stalled on slot 1 while slots 2 and 3 sit idle.
- **Suggested Fix:** Retry `try_lock()` across `1..=slot_count` in a short-sleep polling loop (e.g., 100–250 ms) after emitting the waiting notice so a waiter claims whichever slot frees first.

### CB-1293 — `check_all_hygiene_and_sizes` creates three separate `CfgTestSubmoduleCache` instances, re-reading and re-lexing parent module files 3× from disk
- **Severity:** `P3`
- **Location:** `xtask/src/layers/mod.rs:152-158` (`check_all_hygiene_and_sizes`), `xtask/src/layers/hygiene.rs:38`, `xtask/src/layers/lint_policy.rs:360`, `xtask/src/layers/test_hygiene.rs:33`
- **Evidence:** `check_all_hygiene_and_sizes` shares one `WorkspaceRsCache`, yet `hygiene`, `lint_policy`, and `test_hygiene` each instantiate a fresh `CfgTestSubmoduleCache::default()`. `CfgTestSubmoduleCache::parent_state` (`xtask/src/rust_lex.rs:247-259`) performs raw `std::fs::read_to_string`, `blank_comments_and_literals`, and `strip_cfg_test_items` for every parent module file.
- **Trigger / Impact:** Every `cargo xtask layers` / `ci quick` / `ci policy` run performs 3 redundant passes of disk reads and lexing of every parent module file in the workspace.
- **Suggested Fix:** Share one `CfgTestSubmoduleCache` across all three checks in `check_all_hygiene_and_sizes` (or back it by `WorkspaceRsCache` so parent files are never re-read or re-blanked).

### CB-1294 — Per-frame `O(N^2)` linear search in `estimate_navigator_needed_height` under `NestedResultsUnderData` mode
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/leading_dock/state.rs:573-587` (`estimate_navigator_needed_height`), `crates/ui-egui/src/egui_shell/leading_dock.rs:199`
- **Evidence:** When the Family pane is open in `NestedResultsUnderData` mode, `estimate_navigator_needed_height` iterates every `node` in `visible_nodes` and linearly scans `app.nav.all_entries.iter().find(|e| &e.sheet_id == id)` (line 578) to check `has_duplicate_title && subtitle.is_some()`.
- **Trigger / Impact:** Performs `O(N^2)` sheet-ID comparisons on every egui frame for large workbooks in nested navigator mode.
- **Suggested Fix:** Store `is_two_line: bool` on `VisibleNavNode` when constructed in `collect_visible_nav_nodes` (where the `NavigatorEntry` is already borrowed), making `estimate_navigator_needed_height` `O(N)` with zero lookups.

### CB-1295 — Unused `TextLayoutContext` scratch buffers and per-run `Vec` allocations in `harfrust` shaping
- **Severity:** `P3`
- **Location:** `crates/text/src/shaping/layout_ctx.rs:74-75` (`TextLayoutContext`), `crates/text/src/shaping/ot_shape.rs:41-54,121-162,474-506` (`THREAD_HARF_BUF`, `shape_sfnt_run`, `itemize_export_runs`)
- **Evidence:** `TextLayoutContext` allocates and clears `export_run_scratch` and `glyph_scratch`, yet neither field is ever read or written anywhere in `crates/text`. Meanwhile `itemize_export_runs` allocates a fresh `Vec` per span line, `shape_sfnt_run` allocates a fresh `Vec<OtShapedGlyph>` per shaped run, `ot_shape.rs:42` duplicates `TextLayoutContext::harf_buf` with a separate `THREAD_HARF_BUF` thread-local, and `crates/svg/src/writer/text.rs:159` / `crates/pdf/src/writer/stream.rs:767` still call stateless outlining entry points instead of threading a `TextLayoutContext`.
- **Trigger / Impact:** Export measurement and outlined text rendering still allocate per span/run despite `TextLayoutContext` existing, while two dead fields and a duplicate thread-local buffer add maintenance and memory overhead.
- **Suggested Fix:** Wire `export_run_scratch` into `itemize_export_runs_into`, reuse a scratch `Vec<OtShapedGlyph>` on `TextLayoutContext` (or iterate `harf_buf` directly), remove unused `glyph_scratch` and duplicate `THREAD_HARF_BUF`, and hold a `TextLayoutContext` on `SvgRenderCtx` / `StreamCtx`.

#### Pass 4 — Simplification and maintainability

### CB-1296 — Duplicated recursive `PATH_PARAM_KEYS` JSON sanitizer in `crates/mcp` vs `crates/engine`
- **Severity:** `P3`
- **Location:** `crates/mcp/src/formats/mod.rs:105-149` (`sanitize_command_params`, `sanitize_split_root_params`), `crates/engine/src/path_policy/roots.rs:158-186` (`sanitize_param_value`, `sanitize_path_field`)
- **Evidence:** `crates/mcp/src/formats/mod.rs` re-implements the recursive `Value::Object`/`Value::Array` traversal over `PATH_PARAM_KEYS` in `sanitize_split_root_params` and manually dispatches all 4 `ExternalPathPolicy` variants in `sanitize_command_params`, duplicating `sanitize_param_value` / `sanitize_path_field` already maintained in `crates/engine/src/path_policy/roots.rs`.
- **Trigger / Impact:** Security fixes to path-parameter sanitization (such as split-root directionality or new path-key shapes) must be updated in two separate crates, creating drift risk on a security boundary.
- **Suggested Fix:** Expose `ExternalPathPolicy::sanitize_json_params(&self, val: &mut Value) -> Result<(), EngineError>` in `curvebook-engine` (delegating to `sanitize_param_value`) and replace `sanitize_split_root_params` and the 4-way match in `crates/mcp/src/formats/mod.rs::sanitize_command_params` with a single call to it.

### CB-1297 — Four-way duplicated unequal-variance one-way ANOVA emission in `run_one_way_anova`
- **Severity:** `P3`
- **Location:** `crates/stats/src/anova/sheet/one_way/mod.rs:88-180,327-414` (`run_one_way_anova`)
- **Evidence:** `OneWayMethod::WelchAnova`, `BrownForsytheAndWelch`, `LognormalWelch`, and `LognormalWelchBf` duplicate ~180 lines of nearly identical emission code (computing `base` and `unequal_variance_one_way_anova`, building the ANOVA tab, pushing the `effect-sizes` tab + scalars, pushing `build_variance_homogeneity_tab`, calling `append_welch_multiplicity`, and calling `append_one_way_checklist`). Drift has already occurred: `WelchAnova` and `BrownForsytheAndWelch` attach the `!base.variance_tests.available` footnote (lines 105-111, 155-161), while `LognormalWelch` and `LognormalWelchBf` omit it.
- **Trigger / Impact:** Future updates to Welch/BF ANOVA scalars, effect-size tabs, variance-test footnotes, or multiplicity wiring must be replicated across 4 match arms, causing silent divergence between linear and lognormal variants.
- **Suggested Fix:** Extract a shared `emit_unequal_var_one_way(..., is_lognormal: bool, include_brown_forsythe: bool)` helper to collapse all 4 match arms and eliminate ~130 lines of duplicated code.

### CB-1298 — `packaging/linux/install.sh` duplicates the 26-line `escape_tryexec`/`escape_exec` awk implementation verbatim
- **Severity:** `P3`
- **Location:** `packaging/linux/install.sh:133-169,179-214`
- **Evidence:** The `.thumbnailer` rewrite block copy-pasted the entire 26-line `escape_tryexec()` + `escape_exec()` Desktop Entry escaping `awk` implementation from the `.desktop` rewrite block directly above it.
- **Trigger / Impact:** Any future fix to `Exec=`/`TryExec=` special-character escaping in one block will silently drift out of sync with the other.
- **Suggested Fix:** Extract a single POSIX shell helper function sharing one `awk` escaping implementation for both `.desktop` and `.thumbnailer` files.

### CB-1299 — Duplicated Windows vs. Linux GPU adapter ranking and lazy surface-probing logic in `scale_and_app.rs`
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window/scale_and_app.rs:320-410,486-578` (`windows_adapter_rank_key`, `rank_windows_adapter_indices`, `select_windows_adapter_index_with`, `linux_adapter_rank_key`, `rank_linux_adapter_indices`, `select_linux_adapter_index_with`)
- **Evidence:** The 26-line `device_rank` scoring matrix (`prefer_cpu` + `PowerPreference` × `DeviceType`), index-sorting helper, and lazy `probe_surface` selection loop are duplicated verbatim between the Windows and Linux blocks in a 1,123-LOC file approaching the 1,200-LOC `xtask layers` ceiling.
- **Trigger / Impact:** Future changes to `DeviceType`/`PowerPreference` ranking or surface-probing semantics must be mirrored across two platform-gated copies, risking silent cross-OS drift.
- **Suggested Fix:** Extract a shared `device_type_rank(device_type, power_preference, prefer_cpu) -> u8` and a single generic `select_ranked_adapter_index` helper used by both platforms.

### CB-1300 — Dead `raw_legend_entries` collection and per-panel throwaway `local_cache` in `compile_protrusion_grid_layout`
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/protrusions.rs:560,579,653-656` (`compile_protrusion_grid_layout`)
- **Evidence:** Line 560 calls `let raw_legend_entries = collect_panel_legend_entries(&pass1_panels, &pass1_graphs, ctx.reading_order);`, never uses it, and explicitly calls `drop(raw_legend_entries)` at line 579 right after `prepare_layout_shared_legend` (`shared_legend.rs:49`) calls `collect_panel_legend_entries` a second time. Separately, line 653 constructs a fresh empty `local_cache = BTreeMap::new()` inside the Pass-2 `for` loop on every panel and immediately discards it.
- **Trigger / Impact:** Redundantly clones all panel `LegendEntry` structs on every protrusion-grid compile, and dead Pass-2 cache boilerplate prevents scene reuse across identical panels.
- **Suggested Fix:** Remove lines 560 and 579 (`raw_legend_entries`), and hoist Pass-2 caching outside the loop (keyed by `(graph_sheet_id, suppression_key, target_canvas)`) or remove the unused `local_cache` parameter.

### Deep-dive pass (`v0.1.0-beta.5..8bef31c5`, Passes 1–4)

_34 verified findings (`CB-1301`–`CB-1334`; 0 `P0`, 4 `P1`, 12 `P2`, 18 `P3`)._

#### Pass 1 — Bugs and unintended behaviour

### CB-1301 — Stale `Session.recalc_fingerprints` across non-cached recalc commands causes silent early-cutoff staleness
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/project/mod.rs:102-112` (`recalculate_dirty_with_links_and_warnings`), `crates/engine/src/lib.rs:1098,1243-1246,1313-1315,1400` (`Session::execute_fast_set_cell_with_hook`, `Session::execute_typed_with_hook`, `Session::recalculate_all_with_report_cancellable`)
- **Evidence:** `Session.recalc_fingerprints` is only updated by the fast `table.setCell` path (`lib.rs:1098`), `mutate_doc_data_sheet_and_recalc_inner` (`cmd/table/cells.rs:315,325`), and `Session::recalculate_all_with_report_cancellable` (`lib.rs:1400`), and only cleared on `clears_fingerprints_on_mutate`, undo/redo, and rollback. Every other mutating command (`table.pasteLink`, `table.importCsv`, `table.convert`, `table.setSubcolumnMode`, `table.simulate`, `info.setConstant`, `info.deleteConstant`, `analysis.update`, `sheet.applyPipeline`, `sheet.extract`) calls `recalculate_dirty_with_links_and_warnings` / `recalculate_dirty_with_links_report` with `fingerprint_cache: None`, updating `ResultSheet`s to `ResultStatus::UpToDate` for the new state while leaving stale fingerprints from the prior state in `Session.recalc_fingerprints`.
- **Trigger / Impact:** (1) On `ds-1` (`[10, 20, 30]`) with `DescriptiveStats` `res-1`, `table.setCell(0, 0, 10.0)` caches `recalc_fingerprints["res-1"] = FP([10, 20, 30])` (`mean = 20.0`, `UpToDate`). (2) Mutating `ds-1` to `[100, 20, 30]` via `table.pasteLink` / `table.importCsv` / `table.simulate` (or mutating an info constant via `info.setConstant`) recomputes `res-1` to `mean = 50.0` (`UpToDate`) while leaving `FP([10, 20, 30])` in `recalc_fingerprints`. (3) Editing `(0, 0)` back to `10.0` via `table.setCell` computes `input_fp == cache.get("res-1")` with `existing.status == UpToDate` and early-cuts off (`RecomputeOutcome::Unchanged`), silently leaving `res-1` stuck at `mean = 50.0` (`UpToDate`) even across `project.recalculate`.
- **Suggested Fix:** Thread `&mut ctx.session.recalc_fingerprints` into `recalculate_dirty_with_links_and_warnings`, `recalculate_dirty_with_links_report_force_seed_links`, and `exec_analysis_update` (or invalidate affected `recalc_fingerprints` entries whenever any command recalculates without the cache).

### CB-1302 — MCP `save_file` and `resolve_project_save_exporter_with_policy` fail with `PathEscape` on valid `--automation-write-root` paths under disjoint `SplitRoots`
- **Severity:** `P1`
- **Location:** `crates/mcp/src/formats/mod.rs:210-216` (`validate_inferred_save_extension`), `crates/engine/src/services/formats.rs:214-230` (`resolve_project_save_exporter_with_policy`), `crates/engine/src/path_policy/mod.rs:427-467` (`ExternalPathPolicy::is_dir`, `is_unpacked_project_dir`, `is_unpacked_project_path`)
- **Evidence:** After resolving a write path via `resolve_mcp_write_path`, both `validate_inferred_save_extension` (`crates/mcp/src/formats/mod.rs:212`) and `resolve_project_save_exporter_with_policy` (`crates/engine/src/services/formats.rs:228-229`) call `policy.is_unpacked_project_path` / `policy.is_unpacked_project_dir` / `policy.is_dir` on the write destination. All three methods in `crates/engine/src/path_policy/mod.rs:427-467` enforce `self.guard_for_read(raw_path)?` instead of `guard_for_write`.
- **Trigger / Impact:** Under disjoint `--automation-read-root /raw --automation-write-root /out`, calling MCP `save_file({ "path": "/out/study.curvebook" })` without an explicit `format` (even with an absolute path strictly inside `/out`) or `resolve_project_save_exporter_with_policy(&policy, &reg, None, "/out/study.curvebook")` always fails with `ErrorCode::PathEscape` because `/out` is not a read root.
- **Suggested Fix:** Add write-scoped directory/unpacked-project probes (`is_write_dir`, `is_unpacked_write_project_dir`, `is_unpacked_write_project_path` using `guard_for_write`) on `ExternalPathPolicy`, and call them from `validate_inferred_save_extension` and `resolve_project_save_exporter_with_policy`.

### CB-1303 — ANCOVA post-hoc tab bypasses `build_multiplicity_tab_with_spec`, falsely labeling unadjusted Fisher LSD intervals as `"Simultaneous CI of Diff."` and `"Adjusted P"`
- **Severity:** `P1`
- **Location:** `crates/stats/src/anova/ancova.rs:1088-1095` (`run_ancova_analysis`), `crates/stats/src/multiplicity_tab.rs:92-125,182-184` (`build_multiplicity_tab_with_options`, `build_multiplicity_tab_with_spec`)
- **Evidence:** `run_ancova_analysis` calls `build_multiplicity_tab_with_options(...)`, which delegates to `build_multiplicity_tab_with_spec(..., None)`. With `spec == None`, `build_multiplicity_tab_with_spec` defaults `ci_coverage` to `IntervalCoverage::Simultaneous` (line 124), labels the P column `"Adjusted P"`, and omits `format_sp8_6_family_footnote` (lines 182-184).
- **Trigger / Impact:** Running ANCOVA with `MultiplicityMethod::FisherLsd` or `None` labels marginal single-contrast CIs as `"95% Simultaneous CI of Diff."`, labels raw P values as `"Adjusted P"`, and omits the family-size / error-rate / expected-false-positives (`m * alpha`) footnote; FWER/FDR ANCOVA tabs also omit the family footnote.
- **Suggested Fix:** Call `crate::multiplicity::build_multiplicity_tab_with_spec(&res.pairwise_comparisons, "Covariate-adjusted pairwise comparisons (EMMs)", p_fmt, spec.confidence_level, spec.show_significance_stars, Some(&ancova_spec.multiplicity))` in `run_ancova_analysis`.

### CB-1304 — `read_linux_drm_connected_devices` reads non-existent `/sys/class/drm/cardN-CONN/device/{vendor,device}`, breaking Linux DRM GPU ranking on every real kernel
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window/gpu_startup.rs:553-591` (`read_linux_drm_connected_devices`)
- **Evidence:** For each connector entry `/sys/class/drm/cardN-<connector>`, line 573 constructs `entry_path.join("device")` and reads `vendor` and `device` inside it (lines 574-579). On real Linux sysfs, `cardN-<connector>/device` is a symlink to `../../cardN` (the DRM card directory, which has no `vendor`/`device` files); the PCI device attributes live one level deeper at `/sys/class/drm/cardN/device/{vendor,device}` (or `entry_path/device/device/{vendor,device}`). Unit tests passed only because they mocked `card0-eDP-1/device/vendor`.
- **Trigger / Impact:** On every real Linux system, `read_linux_drm_connected_devices(Path::new("/sys/class/drm"))` hits `ENOENT` on every connector and returns `vec![]`, completely disabling Linux built-in-panel and connected-display GPU ranking on X11 and on Wayland compositors without `zwp_linux_dmabuf_v1` v4.
- **Suggested Fix:** Return both `card{digits}` and `connector_suffix` from `parse_drm_connector_suffix`, read `drm_root.join(format!("card{card_digits}")).join("device/{vendor,device}")`, and update unit tests to match real Linux sysfs layout.

### CB-1305 — Stage 2 exclusion filters and stale Stage 1 numeric asterisk flags corrupt `MultipleVariables` `LiteralText` columns before `reparse_target_literal_text_columns` runs
- **Severity:** `P2`
- **Location:** `crates/transform/src/import.rs:169-223,739-749,1087-1118` (`apply_import_link_pipeline`, `apply_stage2_filter`, `reparse_target_literal_text_columns`)
- **Evidence:** Stage 1 parses delimited text under `CellParseMode::Numeric` (turning unquoted `"123*"` into `Cell { value: Number(123.0), excluded: true }` when `parse_asterisk_exclusions` is true, `"Na"` into `Cell::Empty`, and `"007"` into `Number(7.0)`). Stage 2 runs `apply_row_exclusion_predicate` (line 740) and `apply_filter_pattern` (line 743) on those mis-parsed cells. Stage 3 then calls `reparse_target_literal_text_columns`, which reparses `"123*"` under `LiteralText` (`excluded: false`) and executes `if has_stage2_exclusions { reparsed.excluded |= cell.excluded; }` (lines 1111-1113), copying Stage 1's stale numeric asterisk exclusion whenever any unrelated Stage 2 filter is configured.
- **Trigger / Impact:** Importing or pasting CSV into a `MultipleVariables` `Categorical`/`Label` (`LiteralText`) column containing unquoted `"123*"` with any unrelated `filter_pattern` or `exclude_row_predicate` falsely marks `"123*"` as excluded; `filter_pattern: Some("Na")` or `Some("007")` fails to match `"Na"` (parsed as `Empty`) or `"007"` (parsed as `7`) in `LiteralText` columns.
- **Suggested Fix:** Reparse `LiteralText` destination columns before Stage 2 `apply_row_exclusion_predicate`/`apply_filter_pattern` when `!transpose && reshape.is_none() && unstack_group_column.is_none() && baseline.is_none()`; when post-Stage-3 reparsing is required, track Stage-2 exclusions separately from Stage-1 numeric asterisk exclusions.

### CB-1306 — `OneWayMethod::TrimmedMeansAnova` defaults to `HolmBonferroni` multiplicity in `crates/doc` while `run_one_way_anova` silently ignores `anova_spec.multiplicity`
- **Severity:** `P2`
- **Location:** `crates/doc/src/analysis/biostats_anova.rs:72,84-92,154-164` (`OneWayMethod::default_all_pairs_multiplicity`, `default_vs_control_multiplicity`, `OneWayAnovaSpec::for_method`), `crates/stats/src/anova/sheet/one_way/mod.rs:415-487` (`run_one_way_anova`)
- **Evidence:** `OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)` sets `multiplicity.method = HolmBonferroni` (and `default_vs_control_multiplicity(c)` sets `HolmBonferroni` with `control_column: Some(c)`), yet the `TrimmedMeansAnova` arm in `run_one_way_anova` never reads `anova_spec.multiplicity`, produces zero pairwise comparisons, and emits no error or note while `out.analysis.kind` still records `HolmBonferroni`.
- **Trigger / Impact:** Any user or caller constructing `OneWayAnovaSpec::for_method(TrimmedMeansAnova)` or requesting post-hoc comparisons on Trimmed-Means ANOVA silently receives no pairwise results while the spec claims `HolmBonferroni`.
- **Suggested Fix:** Either execute pairwise Yuen trimmed-mean contrasts (via `yuen_unpaired_diff_and_se`) honoring `anova_spec.multiplicity`, or set `TrimmedMeansAnova`'s default multiplicity to `None` and emit an explicit error/checklist note when `multiplicity.method != MultiplicityMethod::None`.

### CB-1307 — `HangWatchdog` fails to set `stall_active` when `write_hang_report_atomic` fails, causing 500 ms log spam and lost stall-recovery metrics
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/hang_watch.rs:540-559` (`HangWatchdog::spawn_with_config`)
- **Evidence:** `stall_active = true` is only set inside `if write_hang_report_atomic(...).is_ok()` (lines 542-544), while line 545 unconditionally logs `hang_watch.stall` whenever `!stall_active`, and line 550 gates `beacon.record_stall_recovery(last_stall_ms)` and `hang_watch.recovered` on `else if stall_active`.
- **Trigger / Impact:** If `<data_dir>/logs` is read-only, full, or rejected by `ConfinedDir`, any UI stall >= 3 s retries atomic writes and appends duplicate `hang_watch.stall` entries to `startup.log` every 500 ms for the entire stall, and never increments `stall_count`/`max_stall_ms` on recovery.
- **Suggested Fix:** Track `stall_active` independently from `report_written` so `hang_watch.stall` logs once per stall and `record_stall_recovery` always runs on recovery regardless of disk write failure.

### CB-1308 — `HangBeacon` measures frame and stall durations with wall-clock `SystemTime::now()` instead of a monotonic clock, causing false hang reports on clock jumps / sleep-wake
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/hang_watch.rs:80-83,163-191,219-232,534-537` (`now_epoch_ms`, `HangBeacon::enter_phase`, `HangBeacon::end_frame`, `HangBeacon::elapsed_stall_ms`)
- **Evidence:** `HangBeacon` stamps `frame_start_epoch_ms` and compares `now_ms.saturating_sub(start)` against `DEFAULT_STALL_THRESHOLD_MS` using wall-clock `SystemTime::now()` (unlike `FirstFrameHangGuard` in `gpu_startup.rs:635`, which uses monotonic `Instant::now()`).
- **Trigger / Impact:** A forward wall-clock jump >= 3 s during an active frame (NTP step, laptop sleep/resume, VM resume) triggers spurious `hang-report-<pid>.txt` writes, false `hang_watch.stall` logs, and inflated `recent_frame_ms`/`max_stall_ms`; a backward jump delays real hang detection.
- **Suggested Fix:** Measure elapsed frame/stall durations using monotonic `Instant` offsets relative to a `HangBeacon` creation `Instant`, reserving `now_epoch_ms()` for the report's `timestamp_epoch_ms` metadata field.

### CB-1309 — `Edit > Undo`/`Redo` menu labels ignore live buffered Trailing Studio edits because `apply_live_item_override` only overrides `enabled`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:70-75` (`apply_live_item_override`), `crates/ui-egui/src/menus/menu_bar.rs:316-324` (`build_edit_menu`)
- **Evidence:** During live desktop frames (`apps/curvebook/src/gui_window.rs:617`), `win.app_mut().egui_views` is moved out via `std::mem::take`, leaving `app.egui_views.trailing_studio` empty while `render_egui_shell_frame_with_host` runs. `MenuBarCacheKey::from_app` receives the live `ctx_in.has_pending_edit` and invalidates the cache, then calls `collect_in_window_menu_sections(app)` -> `build_edit_menu(app)` (`menu_bar.rs:319`), which reads the moved-out empty `trailing_studio` (`false`) and formats `"Undo <previous_action>"` / `"Redo <previous_action>"`. `apply_live_item_override` (`menu_parity.rs:72-75`) patches `item.enabled` using live `has_pending_edit`, but never resets `item.label` back to plain `"Undo"`/`"Redo"`.
- **Trigger / Impact:** Make a buffered Trailing Studio edit (before flush) when the undo stack has a prior command (e.g., `"Create Graph"`). Opening `Edit` displays `"Undo Create Graph"` (enabled) and `"Redo <old>"` (disabled), even though clicking Undo will undo the buffered studio edit rather than `"Create Graph"`.
- **Suggested Fix:** In `apply_live_item_override` (`menu_parity.rs:72-75`), when `has_pending_edit` is `true`, also reset `item.label` to `app.tr("menu.edit.undo").to_owned()` for `"edit.undo"` and `app.tr("menu.edit.redo").to_owned()` for `"edit.redo"` (or pass `has_pending_edit` into `collect_in_window_menu_sections` / `build_edit_menu`).

### CB-1310 — Hold-to-engage `Space` pan does not gate on window focus or active canvas drags, aborting in-flight annotation/layout drags
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/state.rs:143-163` (`can_engage_space_pan`, `sync_space_pan_engaged`), `crates/ui-egui/src/egui_shell/canvas_view.rs:525-527` (`render_canvas_view_for_sheet`), `crates/ui-egui/src/egui_shell/canvas_view/embedded_objects.rs:353-356,492` (`render_graph_embedded_objects`)
- **Evidence:** `can_engage_space_pan` / `sync_space_pan_engaged` check `i.key_down(Key::Space)` without checking `i.focused` (OS window focus) or whether a canvas object drag is already in flight (`state.image_gesture.is_some() || state.layout_drag.is_some() || state.direct_label_drag.is_some() || state.user_guide_drag.is_some()`). When `space_pan_engaged` flips `true`, `canvas_view.rs:527` sets `hud_ctx_in.enabled = false`, causing `embedded_objects.rs:356` to drop `state.image_gesture = None` and emit `disabled_reason: Some("modal dialog is active")`.
- **Trigger / Impact:** (a) Pressing `Space` while mid-drag moving/resizing/rotating a graph annotation or layout panel immediately aborts and drops the drag. (b) Holding `Space` over the canvas and Alt+Tabbing / losing window focus can leave `space_pan_active` latched if key-up is missed, keeping canvas HUD overlays disabled on return.
- **Suggested Fix:** Gate `can_engage_space_pan` / `sync_space_pan_engaged` on `ui.input(|i| i.focused)` and `state.image_gesture.is_none() && state.layout_drag.is_none() && state.direct_label_drag.is_none() && state.user_guide_drag.is_none()` (unless `state.space_pan_dragging` is already true).

### CB-1311 — In-situ term definition popover relies on `FrameInspectMeta::entries` for non-occluding placement, which is empty on normal desktop frames
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/ui_kit/term_definitions.rs:414-437,499-511` (`modal_option_group_bottom`, `render_active_term_definition_popover`), `apps/curvebook/src/gui_window.rs:609-613` (`CurveBookNativeApp::render_window`)
- **Evidence:** `gui_window.rs:613` sets `inspect_meta.set_recording(needs_inspect)`, which is `false` on normal interactive desktop frames (`interactive_accesskit_gating == true` and no live `--control`/MCP request), leaving `meta.entries` empty. `render_active_term_definition_popover` computes `selected_radios` (lines 499-509) and `modal_option_group_bottom(meta, avoid_rect)` (line 510) solely from `meta.entries`.
- **Trigger / Impact:** In production desktop sessions, `selected_radios` is always empty and `card_bottom` is always `None`, silently disabling selected-radio avoidance and below-card fallback placement whenever a term popover cannot fit to the right of its trigger (while headless tests pass because `FrameInspectMeta::default()` has `recording: true`).
- **Suggested Fix:** Record selected-radio and option-group rects into a small per-pass `ctx.data` hint struct (or enable `meta.recording` while `ActiveTermPopover` is present) instead of relying on `FrameInspectMeta::entries`.

### CB-1312 — `recent_action_is_enabled` omits `engine_command_ui_enabled`, showing invalid frozen-sheet / non-data commands as enabled in Command Palette Recents
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/search_engine/mod.rs:535-547` (`recent_action_is_enabled`), `crates/ui-egui/src/menus/tooltips.rs:146-160` (`engine_command_ui_enabled`)
- **Evidence:** `CommandPaletteState::collect_matches` and `command_tooltip` gate engine commands on `(spec.enabled)(session) && engine_command_ui_enabled(doc, spec.id)`, whereas `recent_action_is_enabled` (`search_engine/mod.rs:543`) checks only `(spec.enabled)(app.session())`.
- **Trigger / Impact:** Recently used commands (`sheet.freeze`, `sheet.unfreeze`, `sheet.delete`, `table.paste`, `table.pasteTranspose`, `table.sortRows`, `sheet.addFloatingNote`) appear enabled in Command Palette Recents even on frozen data sheets or Graph/Result sheets where they are invalid.
- **Suggested Fix:** Gate `recent_action_is_enabled` line 543 with `&& crate::menus::tooltips::engine_command_ui_enabled(doc, command_id)`.

### CB-1313 — PDF 1.7 `/ActualText` for selectable-mode outlined fallback runs is reversed on RTL text and drops non-leading ligature codepoints
- **Severity:** `P2`
- **Location:** `crates/pdf/src/writer/stream.rs:510-516,730-737` (`emit_selectable_text`, `emit_prepared_outlined_segment`), `crates/pdf/src/writer/fonts.rs:860-883` (`prepare_selectable_span`, `build_outlined_fallback_glyphs`)
- **Evidence:** `emit_selectable_text` BiDi-reorders `line` into `visual_line` (reversing RTL runs) before `prepare_selectable_span` shapes `SpanPdfSegment::Outlined(slice)` via `harfrust`. `emit_prepared_outlined_segment` then builds `actual_text` from `glyphs.iter().map(|g| g.codepoint).collect()` — unlike `emit_outlined_text` (`stream.rs:784`), which uses the pre-BiDi logical `line.spans`. Because `emit_ot_run_outlines` (`crates/text/src/glyph_paths/mod.rs:399`) stores only `cluster_char(slice, ot.cluster)`, N-to-1 ligatures emit a single `PositionedGlyphOutline`.
- **Trigger / Impact:** In default selectable PDF 1.7 export (`outline_text: false`), RTL text (Hebrew/Arabic) falling back to outlined glyphs emits `/ActualText` in reversed visual order (scrambling copy-paste), and multi-codepoint ligatures shaped by `harfrust` drop trailing codepoints from `/ActualText`.
- **Suggested Fix:** Preserve the pre-BiDi logical UTF-8 slice on `PreparedPdfSegment::Outlined` and pass it directly to `begin_actual_text_span` instead of collecting `glyph.codepoint`.

### CB-1314 — `nested_graph_unit_summary` misreports bars and 95% CI error bars for `UnifiedV1` `NestedTable` graphs with `n = 2..3` units
- **Severity:** `P2`
- **Location:** `crates/chart/src/column_grouped/nested.rs:303-375` (`nested_graph_unit_summary`), cf. `crates/chart/src/column_grouped/summary_bars.rs:16-24` (`effective_raw_error_bars`), `crates/chart/src/column_grouped/items.rs:323-324,381-383` (`render_bar_item_oriented`)
- **Evidence:** For `UnifiedV1` graphs with `n <= 3` and `ErrorBarSpec::default()`, `effective_raw_error_bars` suppresses default 95% CI error bars on `BarWithReplicates { replicate_overlay: Some(_), .. }` and `AlignedDotPlot`, and `render_bar_item_oriented` draws crossbars + points (`small_n_points_only`, no bars, no error bars). `nested_graph_unit_summary` only clears `effective_err` at `n_units == 1` (`nested.rs:305`) and unconditionally sets `shows_bars = true` for `BarWithReplicates` (`nested.rs:313`).
- **Trigger / Impact:** A default `UnifiedV1` `NestedTable` bar+replicates graph with `n = 2` or `3` biological units/group renders points + crossbars only, while its bottom caption falsely prints `"bars show 95% CI of unit means"` (and `"error bars show 95% CI of unit means"` for `AlignedDotPlot`).
- **Suggested Fix:** Mirror `effective_raw_error_bars` in `nested_graph_unit_summary` (clearing `effective_err` and suppressing `shows_bars` when `small_n_points_only` applies).

### CB-1315 — CLD caption in `render_cld_labels_oriented` lacks canvas-width fitting and collides vertically with `render_nested_unit_caption`
- **Severity:** `P2`
- **Location:** `crates/chart/src/column_grouped/brackets_cld.rs:536-547` (`render_cld_labels_oriented`), `crates/chart/src/column_grouped/nested.rs:397` (`render_nested_unit_caption`), `crates/chart/src/column_grouped/mod.rs:479,540-549`
- **Evidence:** Unlike `render_nested_unit_caption` (`nested.rs:391-395`), `render_cld_labels_oriented` never measures `cld.caption` against `scene.width_pt` before emitting centered `TextAnchor::Middle` text at `6.5..7.5 pt`. Furthermore, although `column_grouped/mod.rs:479` reserves `cld_reserved_bottom_margin_pt(...) + bottom_caption_extra_pt` for both captions, `render_cld_labels_oriented` places the CLD caption at `y = scene.height_pt - 4.0` while `render_nested_unit_caption` places the nested caption at `y = scene.height_pt - 5.0` at the same X center (`0.5 * scene.width_pt`).
- **Trigger / Impact:** Narrow single-column or layout-panel figures with CLD overlays clip the caption off both edges, and any Nested graph with CLD letters renders both captions directly on top of each other.
- **Suggested Fix:** Fit/scale `cld.caption` to `(scene.width_pt - 12.0).max(40.0)` via `measure_text_pt_with_typography`, and offset `render_nested_unit_caption` upward by `cld_reserved_bottom_margin_pt(resolved_cld.is_some())` when a CLD caption is present.

### CB-1316 — Mixed exact/asymptotic Spearman correlation matrix misstates `"significance could not be reached"` for the entire matrix
- **Severity:** `P3`
- **Location:** `crates/stats/src/multivariate/sheet/mod.rs:140-165` (`run_correlation_matrix_branch`)
- **Evidence:** Line 155 filters `adj_mins` down to `exact_adj_mins` (only pairs with `n_ij <= 9`) before calling `build_family_unreachable_alpha_note(&exact_adj_mins, ...)` at line 159, which compares `unreachable_count == exact_adj_p_mins.len()` (`crates/stats/src/exact_min_p.rs:648-652`). When pairwise missingness produces both `n_ij <= 9` (exact, unreachable) and `n_ij >= 10` (asymptotic, `raw_min = 0.0`) pairs, `unreachable_count == exact_adj_mins.len()` triggers the all-pairs unreachable message even though the asymptotic pairs can reach significance.
- **Trigger / Impact:** A 3-variable Spearman matrix with one `n = 4` pair (`p_min = 0.0833`) and two `n = 15` pairs emits a footnote and checklist claiming significance could not be reached across the matrix even when the `n = 15` pairs are significant.
- **Suggested Fix:** Pass `&adj_mins` directly to `build_family_unreachable_alpha_note` (asymptotic pairs have `0.0`, so `is_exact_alpha_unreachable` is `false` while `total` reflects the full FDR family).

### CB-1317 — Linux/FreeBSD `SoftwareGl` re-exec replaces the process while `PrimaryInstanceGuard` (and `--control` `live_guards`) are live, skipping `Drop` and leaving stale `instance.json` / control files
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/main.rs:416-441` (`launch_application_with_env`), `apps/curvebook/src/gui_window/scale_and_app.rs:898-908` (`run_native_desktop_with_control_and_presentation`)
- **Evidence:** `main.rs` starts `live_guards` and `PrimaryInstanceGuard::start` (writing `<data_dir>/instance.json`) before calling `run_native_desktop_with_control_and_presentation`, which calls `curvebook_platform::reexec_current_exe_with_env` (`execve(2)`) on the `SoftwareGl` rung without unwinding to drop `single_instance_guard` or `live_guards`.
- **Trigger / Impact:** On `SoftwareGl` fallback re-exec, `PrimaryInstanceGuard::drop` never removes `instance.json` (nor do `live_guards` clean up control files), so the re-exec'd launch with startup files attempts a doomed `try_handoff_to_primary` connect against its own stale `instance.json`.
- **Suggested Fix:** Perform the `SoftwareGl` re-exec check before starting `PrimaryInstanceGuard` / `live_guards` in `main.rs` (or drop them before `execve`).

### CB-1318 — Unpacked project directory fingerprint in `RecentSummaryCache` ignores `document.json`, leaving stale-result counts permanently cached
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/welcome_hub/recent_summary.rs:197-205,327-331` (`stat_fingerprint`, `probe_unpacked_dir`)
- **Evidence:** `probe_unpacked_dir` reads both `manifest.json` and `document.json` (for `counts.stale`), but `stat_fingerprint` only stats `manifest.json`.
- **Trigger / Impact:** Updating `document.json` inside an unpacked project directory (marking results `Dirty` or `UpToDate`) without modifying `manifest.json` produces an identical fingerprint across epochs, so Welcome Hub displays stale `stale` counts indefinitely.
- **Suggested Fix:** Incorporate `document.json`'s `(byte_len, modified_nanos)` into the unpacked-directory `RecentFileFingerprint`.

### CB-1319 — `term_glossary.rs` reuses wrong/misleading `term_def.*` copy for five statistical methods and weighting schemes
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/term_glossary.rs:179-184,239,245` (`two_group_method_definition`, `fit_weighting_definition`)
- **Evidence:** `WeightingScheme::GeneralPowerY(_)` shows title `"Relative 1/Y²"` and `term_def.fit.weight.rel_sq` (`1/Y²`); `WeightingScheme::InverseX` (`1/X`) reuses `term_def.fit.weight.inv_x2` (`1/X²`); and `TwoGroupMethod::{YuenT, PairedYuenT, ShiftFunction}` reuse `term_def.two_group.{welch_t, paired_t, ks}`, contradicting their own labels and `reference_detail` citations.
- **Trigger / Impact:** Scientists hovering or clicking the info trigger on those five options read factually wrong definitions for the selected method or weighting scheme.
- **Suggested Fix:** Add dedicated localized `term_def.*` keys in `crates/ui-egui/locales/catalog.tsv` for all five variants and update `GeneralPowerY`'s title to `"General power 1/|Y|^k"`.

### CB-1320 — Re-selecting active `Symlog10` / `Asinh` in the Axes Specialized Scale dropdown resets `linthresh` / `scale` to `1.0`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/axes_tab/advanced.rs:124-135,158-160` (`render_specialized_scales_and_categorical`)
- **Evidence:** The dropdown options hardcode `GraphAxisScale::Symlog10 { linthresh: 1.0 }` and `GraphAxisScale::Asinh { scale: 1.0 }` and pass the picked value directly to `apply_scale_with_guard`, unlike `colormap_controls.rs:85-88` which preserves existing `linthresh`.
- **Trigger / Impact:** Clicking the already-checked `Symlog10` or `Asinh` item in the Specialized Scale menu silently overwrites a custom `linthresh`/`scale` with `1.0`.
- **Suggested Fix:** Preserve the current `linthresh`/`scale` when `cur_scale` already matches the picked variant.

### CB-1321 — Hardcoded English strings in Preferences General row and modal disclosure modified-count suffix
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/preferences.rs:244-255` (`render_prefs_general`), `crates/ui-egui/src/egui_shell/form_ctx/choices.rs:434-435` (`FormCtx::modal_disclosure_inner`)
- **Evidence:** `"Menu bar access"`, its description, `"Alt key focuses the menu bar"`, and `format!("{label} ({modified_count} modified)")` bypass `tr(locale, ...)`.
- **Trigger / Impact:** All 16 non-English locales display mixed English text in Preferences -> General and in collapsed analysis-dialog disclosures with modified specialist options.
- **Suggested Fix:** Add localized keys to `crates/ui-egui/locales/catalog.tsv` and resolve via `tr(locale, ...)`.

### CB-1322 — Divergent fallback-event recording between `record_tier_fallback_for_slice` and `record_tier_fallback_char` when primary face is absent
- **Severity:** `P3`
- **Location:** `crates/text/src/shaping/ot_shape.rs:508-540` (`record_tier_fallback_for_slice`), `crates/text/src/glyph_paths/mod.rs:447,490-509` (`emit_ot_run_outlines`, `record_tier_fallback_char`)
- **Evidence:** When `!self.has_primary_face()`, `record_tier_fallback_for_slice` emits only `FontFallbackSource::MissingExportFont` and filters whitespace, combining marks, and invisible ignorable characters (`ot_shape.rs:536`). By contrast, `record_tier_fallback_char` (called before `is_combining_mark(ch)` at `glyph_paths/mod.rs:447`) emits both `MissingExportFont` and `RuntimeFontsDir`/`HostSystemFont` and does not filter combining marks.
- **Trigger / Impact:** Exports without a bundled primary font report inconsistent/duplicate `ExportFallbackEvent` entries between measurement and outlining paths.
- **Suggested Fix:** Unify both into one shared `ExportTypography::record_tier_fallback_char` helper with consistent `!has_primary_face()` and combining-mark filtering.

### CB-1323 — Wrapped X-axis scientific multiplier (`× 10ⁿ`) ignores rotated tick descent (`max_num_drop`), overlapping rotated X tick labels
- **Severity:** `P3`
- **Location:** `crates/chart/src/cartesian.rs:678-689` (`emit_axis_end_scientific_multiplier`), `crates/chart/src/xy/mod.rs:1331-1347` (`emit_x_ticks`)
- **Evidence:** When the X-axis scientific multiplier wraps below the axis (`inline_x + m.width_pt > cw - 2.0`), `below_y` is hardcoded to `layout.spine_coord_pt + 13.0 + layout.font_size_pt * 1.15` without incorporating `max_num_drop` from rotated ticks (`tick_angle_deg.abs() > 15.0`).
- **Trigger / Impact:** A `UnifiedV1` linear decimal X-axis in scientific range (`>= 1e6` or `< 1e-4`) with rotated ticks near the right canvas edge draws `×10ⁿ` across the rightmost rotated tick labels.
- **Suggested Fix:** Pass `tick_drop_pt` (`max_num_drop.max(13.0)`) in `AxisEndMultiplierLayout` and place `below_y` at `spine_coord_pt + tick_drop_pt + font_size_pt * 1.15`.

### CB-1324 — Coalesced embedded-table outer border emits 4 `LineCap::Square` lines, double-blending corners for translucent `border_color`
- **Severity:** `P3`
- **Location:** `crates/chart/src/xy/mod.rs:1902-1916` (`render_styled_embedded_table_with_typography`)
- **Evidence:** `outer` sets `LineCap::Square` on 4 separate `TableBorderSegment::rect_frame` lines; each line extends `0.5 * width_pt` past both endpoints, overlapping by `width_pt × width_pt` at all 4 corners.
- **Trigger / Impact:** Translucent `EmbeddedTableStyle::border_color` (`a < 255`) renders darker double-blended squares at all 4 corners in raster/SVG/PDF output.
- **Suggested Fix:** Emit a single closed `Path2D::rect(bounds)` for the outer frame when all 4 `ExplicitLine` perimeter segments survive intact (still feeding them into `coalesce_table_borders` to suppress coincident gridlines).

#### Pass 2 — Hardening and robustness

### CB-1325 — Unbounded cumulative pixel/layer memory allocation in `resolve_selective_raster_layers` and multi-page PDF pre-rasterization
- **Severity:** `P2`
- **Location:** `crates/render/src/selective_layer.rs:213-250` (`resolve_selective_raster_layers`), `crates/pdf/src/writer/mod.rs:279-293` (`render_pdf_page_refs_with_limits_and_typography`)
- **Evidence:** `resolve_selective_raster_layers` caps each individual layer to `MAX_RASTER_PIXELS`, but enforces no cap on `scene.raster_layers.len()` and no cumulative pixel budget across layers. In `crates/pdf/src/writer/mod.rs:279-293`, every page's raster layers (up to `MAX_PDF_PAGES = 64`) are pre-rasterized into `resolved_layers_per_page` (holding all uncompressed RGBA buffers simultaneously and constructing a new `SceneRenderer::new()` per page) before `MAX_PDF_TOTAL_PRIMITIVES`, `MAX_PDF_TOTAL_PATH_COMMANDS`, or scene bounds checks run.
- **Trigger / Impact:** A scene or multi-page PDF with many non-overlapping `RasterLayer`s can allocate gigabytes of uncompressed RGBA buffers and OOM the process before PDF/SVG byte budgets fire.
- **Suggested Fix:** Enforce a layer-count cap and cumulative pixel budget in `resolve_selective_raster_layers`, run primitive/command/bounds validation before rasterizing, and reuse one `SceneRenderer` across pages (or rasterize per page as streams are encoded).

### CB-1326 — `compile_layout_scene_with_typography` skips `protrusion_grid.validate()`, allowing overflow panic or OOM in `solve_protrusion_grid` on unvalidated programmatic `LayoutSheet`s
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/layout_sheet.rs:189` (`compile_layout_scene_with_typography`), `crates/chart/src/multivariate_layout/protrusions.rs:72-73,182-183,249-250,342-346` (`solve_protrusion_grid`, `solve_1d_tracks`, `first_free_cell`)
- **Evidence:** `compile_layout_scene_with_typography` calls `layout.spec.validate_item_count()` at line 189 as a library-boundary guard, but omits `layout.spec.protrusion_grid.validate()` (deserialized files and MCP JSON are guarded by `LayoutSpec::deserialize` at `crates/doc/src/layout.rs:681`, so only programmatic mutation of `pub` fields on `LayoutSpec` reaches this). `solve_protrusion_grid` computes unchecked `it.col + it.col_span.max(1)` and allocates `vec![0.0; n_tracks]` / `vec![None; n_tracks]`, and `first_free_cell` iterates `start..end` over `row_limit * grid_cols`.
- **Trigger / Impact:** Calling `compile_layout` on a programmatically mutated `LayoutSheet` with `protrusion_grid.enabled = true` and large `row`/`col` panics on integer overflow (debug) or OOMs/CPU-stalls (release).
- **Suggested Fix:** Call `layout.spec.protrusion_grid.validate()` in `compile_layout_scene_with_typography` when enabled, and use `saturating_add` + defensive track-count capping in `solve_protrusion_grid`.

#### Pass 3 — Performance

### CB-1327 — Unconditional per-frame `build_sheet_hover_summary` and duplicate `direct_upstream_sources` scans on every visible Navigator and Family row
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/leading_dock/family_pane.rs:543,607` (`render_family_row`), `crates/ui-egui/src/egui_shell/leading_dock/tree_rows.rs:710` (`render_navigator_row`)
- **Evidence:** On every egui frame, `render_family_row` calls `direct_upstream_sources(doc, &node.sheet_id)` (line 543, allocating and sorting a `Vec<SheetId>`) and then unconditionally calls `build_sheet_hover_summary` (line 607), which calls `direct_upstream_sources` a second time for Graphs/Layouts (or scans all constants and notes for Info sheets) and allocates tooltip strings even when unhovered. `render_navigator_row` (`tree_rows.rs:710`) likewise calls `build_navigator_row_tooltip_summary` -> `build_sheet_hover_summary` unconditionally for every visible row on every frame.
- **Trigger / Impact:** Repeated per-frame dependency-graph traversals, sorts, and `String` allocations across every visible Navigator and Family row on every repaint.
- **Suggested Fix:** Reuse the `direct_upstream_sources` result within `render_family_row` (or cache upstream counts per `(sheet_id, mutation_seq)`), and compute hover tooltip summaries lazily only when `resp.hovered()` / `resp.has_focus()` (or when `meta` inspection is active).

### CB-1328 — Per-row 6× redundant `layout_no_wrap` + `String` allocations in `paint_unified_search_row_content`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/command_palette/mod.rs:69-79,739-741` (`palette_kind_badge_rail_width`, `paint_unified_search_row_content`)
- **Evidence:** Every visible two-line row calls `palette_kind_badge_rail_width`, which lays out all 6 `UnifiedSearchKind::ALL` badges with `label.to_owned()` and `painter.layout_no_wrap`.
- **Trigger / Impact:** ~60 redundant text layouts and `String` allocations per Command Palette frame (for ~10 visible rows) to recompute a constant rail width.
- **Suggested Fix:** Compute `palette_kind_badge_rail_width` once per frame in `render_palette_rows` (or cache in `ctx.data` by `(locale, font_size, ppp)`) and pass `rail_w` into `paint_unified_search_row_content`.

### CB-1329 — Per-frame `TexCache` clone on cache hits in `brand::texture_for_size` and `change_graph_type`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/brand.rs:306-309` (`texture_for_size`), `crates/ui-egui/src/egui_shell/graph_modals/change_graph_type.rs:489-491`
- **Evidence:** Both callers use `ctx.data(|d| d.get_temp::<TexCache<_>>(cache_id))`, which clones the entire `TexCache` `Vec` (including two `String` fields per `CgtPreviewTexKey`) on every frame even on cache hit.
- **Trigger / Impact:** Unnecessary per-frame heap allocations on Welcome Hub, Command Palette, About, and Change Graph Type frames.
- **Suggested Fix:** Look up in place via `ctx.data_mut(|d| d.get_temp_mut_or_insert_with(cache_id, || TexCache::new(...)).get(ctx, &key))`.

### CB-1330 — Uncached per-frame `collect_project_reopen_rollup` scan while reopen banner is armed
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:100-107` (`detect_bottom_banner`)
- **Evidence:** While `reopen_armed && !reopen_dismissed`, `detect_bottom_banner` calls `collect_project_reopen_rollup(doc)` on every frame, scanning all `result_sheets` and `data_sheets.linked_regions` and allocating two `Vec<(SheetId, String)>`s without `mutation_seq` caching (unlike `CachedGraphClipWarnings` directly below).
- **Trigger / Impact:** Per-frame `O(sheets + links)` scans and allocations on large reopened workbooks until the banner is dismissed.
- **Suggested Fix:** Cache `ProjectReopenRollup` keyed by `app.mutation_seq()` in `ctx.data` or `CenterStageEguiState`.

### CB-1331 — Per-path `CompactPathWriter` heap allocations and unconditional `str::parse::<f64>` per vertex in SVG export
- **Severity:** `P3`
- **Location:** `crates/svg/src/writer/path.rs:171-237,369-386` (`CompactPathWriter::new`, `format_xy`, `move_to`, `write_path_d_into`)
- **Evidence:** `write_path_d_into` (and `format_local_glyph_path_d` at `text.rs:273`) instantiates a fresh `CompactPathWriter::new()` per `<path>` / glyph def, allocating 5 `String::with_capacity(16)` buffers plus 2 cloned `String`s per `MoveTo` (`subpath_start`). `format_xy` (lines 213–214) unconditionally calls `self.tx_buf.parse::<f64>()` and `self.ty_buf.parse::<f64>()` on every vertex even though `cur_x_q`/`cur_y_q` are only read inside `try_relative_axis` on axis-aligned `H`/`V` `LineTo`s.
- **Trigger / Impact:** Dense SVG vector exports perform `7×` per-path heap allocations and `2×` per-vertex float parses unnecessarily.
- **Suggested Fix:** Hold a single reusable `CompactPathWriter` on `SvgRenderCtx` (or use stack buffers like `crates/pdf/src/writer/stream.rs:1049`), and defer `parse::<f64>()` to `try_relative_axis` when `same_y`/`same_x` holds.

#### Pass 4 — Simplification and maintainability

### CB-1332 — Unused `EguiMemoryGc` plugin registered on every `egui::Context` with zero production callers
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/memory_gc.rs:17-88` (`EguiMemoryGc`, `keep_alive_in_ctx`), `crates/ui-egui/src/egui_shell/tokens.rs:605` (`Tokens::apply_theme_to_ctx`)
- **Evidence:** `Tokens::apply_theme_to_ctx` registers `EguiMemoryGc` on every context so `on_end_pass` runs every pass, yet `keep_alive_in_ctx` / `EguiMemoryGc::keep_alive` have zero callers outside `memory_gc.rs` unit tests.
- **Trigger / Impact:** Dead plugin scaffolding adds per-pass dispatch overhead and maintenance surface with no live eviction behavior.
- **Suggested Fix:** Wire real transient `ctx.data` caches through `keep_alive_in_ctx` (or defer registering `EguiMemoryGc` until it has production callers).

### CB-1333 — Duplicated ephemeral-reset and reopen-rollup dispatch in `finish_ui_command_execution` and `finish_engine_intent_side_effects`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/lib.rs:1487-1494` (`UiApp::finish_ui_command_execution`), `crates/ui-egui/src/egui_shell/intents/executors.rs:62-69` (`finish_engine_intent_side_effects`)
- **Evidence:** Both functions execute the identical 8-line `reset_ephemeral_project_state` + `arm_reopen_rollup_if_needed`/`clear_reopen_rollup` block, and `executors.rs:139-140`, `155-156`, and `lib.rs:1423-1424` invoke both back-to-back on every `project.open`/`project.restoreCheckpoint`.
- **Trigger / Impact:** Duplicate state-reset work on project open/restore and drift risk if the matched command lists diverge.
- **Suggested Fix:** Remove the duplicate block from `finish_engine_intent_side_effects` and keep `finish_ui_command_execution` as the single source of truth.

### CB-1334 — `render_raincloud_obs` still emits a raw dense polyline instead of a `kurbo`-fitted cubic Bézier contour
- **Severity:** `P3`
- **Location:** `crates/chart/src/column_grouped/raincloud.rs:155-170` (`render_raincloud_obs`)
- **Evidence:** `#499` updated full violins (`items.rs:1028`) and estimation-plot half-violins (`items.rs:1116`) to use `build_fitted_violin_path(&outer_pts, &base_pts, DEFAULT_CURVE_FIT_TOLERANCE_PT)` under `UnifiedV1` (`!cfg.legacy_v1`), but left `render_raincloud_obs` emitting `Path2D::polygon(&contour)` (~130 `LineTo` vertices) even though `RaincloudRenderCfg` already carries `legacy_v1: bool` (`raincloud.rs:34`).
- **Trigger / Impact:** Raincloud clouds emit ~10× more SVG/PDF vertices and faceted polygon edges under `UnifiedV1` instead of smooth native cubic Béziers.
- **Suggested Fix:** Use `build_fitted_violin_path(&outer_pts, &base_pts, DEFAULT_CURVE_FIT_TOLERANCE_PT)` when `!cfg.legacy_v1`, matching `emit_half_violin_polygon`.

---

### Audit wave `8bef31c5..c58b00b4` (Passes 1–4)

_Scope: every line added or changed in `8bef31c5..c58b00b4` that was not moved verbatim by the crate-extraction PRs (moved code was audited in the previous wave), plus completeness checks of the `CB-1252`–`CB-1334` remediation PRs (#538–#545). All seven review areas completed Passes 1–4: 43 verified findings (`CB-1335`–`CB-1377`; 0 `P0`, 0 `P1`, 12 `P2`, 31 `P3`; 12 Pass 1, 6 Pass 2, 2 Pass 3, 23 Pass 4), including 9 incomplete fixes of earlier findings (`CB-1255`, `CB-1256`, `CB-1259`, `CB-1269`, `CB-1273`, `CB-1305`, `CB-1306`, `CB-1314`, `CB-1325`) and 2 side effects of the `CB-1253` and `CB-1316` fixes. Passes with no verified finding in an area are omitted from that area's block._

#### Area: rendering, charts, text, SVG/PDF, figure integrity · file formats, import, transforms · statistics core/categorical/regression/survival, scales

##### Pass 1 — Bugs and unintended behaviour

### CB-1335 — Incomplete fix of CB-1314: nested caption claims "points are unit means" while a bar is drawn when a group has one unit
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/column_grouped/nested.rs:305-321` (`nested_graph_unit_summary`), `crates/chart-core/src/column_grouped/nested.rs:88-108` (`extract_nested_items`), `crates/chart-core/src/column_grouped/items.rs:325` (`render_bar_item_oriented`)
- **Evidence:** `small_n_omitted` is evaluated with `should_omit_default_small_n_error_bar(&style.gdo, eb, n_units, false, legacy_v1)` before the `else if n_units == 1` branch. That predicate fires for any `n <= 3`, so at `n = 1` it skips the branch that sets `single_unit_omitted_err`, and `if !small_n_omitted { shows_bars = true; }` reports no bar. The renderer differs: `extract_nested_items` already sets `y_error_bars = None` for a single unit, so `small_n_points_only = active_eb.is_none() && item.y_error_bars.is_some()` is `false` and the full bar is drawn. The existing `n = 1` test (`crates/chart/tests/chart_suite/nested_unit_summary.rs:107-126`) uses `replicate_overlay: None`, which never meets the omission predicate.
- **Trigger / Impact:** A default `UnifiedV1` nested bar-plus-replicates graph (`replicate_overlay: Some(_)`, default 95% CI) where a group has one unit. The caption reads "n = 1 donor; points are unit means" although a bar is drawn; before `08a1399f` it correctly read "bars show unit means (inferential error bars omitted for n = 1)". This is a figure-honesty regression.
- **Suggested Fix:** Evaluate the `n_units == 1` branch first (or compute `small_n_omitted` only for `n_units >= 2`), and add a test case with `replicate_overlay: Some(_)`.

### CB-1336 — Methods-report "Figure dispersion" paragraph names error bars that the figure does not draw
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/lib.rs:685-700` (`build_figure_dispersion_paragraph`), `crates/chart-core/src/scales/dispersion.rs:70-105` (`collect_graph_dispersion_labels`)
- **Evidence:** The paragraph is built from the spec only: `collect_graph_dispersion_labels` pushes a label whenever `series.y_error_bars` is `Some` and the archetype can draw Y error bars. Unlike the figure subtitle (`emit_dispersion_subtitle`, `dispersion.rs:175`, which clears the labels unless `scene_has_emitted_error_bars(scene)`), the report path never checks what was rendered. The renderer omits the default CI bar at `n <= 3` (`should_omit_default_small_n_error_bar`, F4.1/SP2.2) and nested extraction drops it at `n = 1`.
- **Trigger / Impact:** A default `UnifiedV1` column graph (bars with replicate overlay, default 95% CI) with three replicates per group draws no error bars and the subtitle correctly omits them, yet the methods report states the error bars represent a 95% CI. The report describes spec intent rather than the rendered figure (pitfall #10).
- **Suggested Fix:** Derive the paragraph from the compiled scene as the subtitle does, or apply the same small-*n* and `n = 1` omission rules per series inside `collect_graph_dispersion_labels`.

### CB-1337 — Incomplete fix of CB-1305: on the transposed import path, `filter_pattern` and the row predicate still see Stage 1 numeric parses of `LiteralText` cells
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs:174` (`apply_import_link_pipeline`), `crates/transform/src/import.rs:754-766` (`apply_stage2_filter`), `crates/transform/src/import.rs:845-870` (`apply_filter_pattern`)
- **Evidence:** The early literal reparse runs only when `ctx.needs_literal_reparse && !ctx.placement.transpose && !raw_fields.is_empty()`. On the transposed path the reparse still happens after Stage 3; `3aab7f7e` only added the `stage2_excluded` mask, which fixes the stale-asterisk half of CB-1305. `apply_filter_pattern` and `apply_row_exclusion_predicate` therefore run on Stage 1 values: `"Na"` is `Cell::Empty` and is skipped by `if cell.is_empty() { continue; }`, and `"007"` is `Number(7.0)`, formatted as `"7"`. The regression test (`crates/transform/src/import_tests.rs:267`) checks `"Na"`/`"007"` only without transposing; its transposed case uses the already-textual pattern `"drop"`.
- **Trigger / Impact:** Importing delimited text with `transpose: true` into a Multiple Variables sheet whose destination column is Categorical or Label, with `filter_pattern: "Na"` or `"007"`, leaves those cells active as `Text("Na")`/`Text("007")`, while the same import without transposing excludes them.
- **Suggested Fix:** On the transposed path, reparse `LiteralText`-bound cells in Stage 2 before the exclusion filters (pre-transpose row `r` maps to destination column `anchor.col + r`, as in `collapse_contiguous_blank_rows_with_headers`), drop the post-transpose reparse and mask, and add a transposed `"Na"`/`"007"` test case.

### CB-1338 — Dispersion subtitle and methods report disclose "Whiskers: …" for nested box/raincloud graphs that fell back to points
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/dispersion.rs:79` (`collect_graph_dispersion_labels`), `crates/chart-core/src/scales/dispersion.rs:164-182` (`emit_dispersion_subtitle`), `crates/chart-core/src/column_grouped/nested.rs:117-127` (`extract_nested_items`)
- **Evidence:** `BoxAndWhisker` and `Raincloud` series always push `whisker_method_label(*method)`, and `emit_dispersion_subtitle` filters only error-bar labels against the scene. `extract_nested_items` replaces box/violin/raincloud with a points-only fallback when `n_units < NESTED_DISTRIBUTION_MIN_UNITS` (5).
- **Trigger / Impact:** A nested-table box plot with fewer than five units in every group draws only points, yet both the subtitle and the methods report state "Whiskers: Tukey 1.5×IQR".
- **Suggested Fix:** Label whiskers only when box/raincloud geometry was emitted (e.g., a scene group checked like `"error-bars"`), or skip series that fell back to points.

##### Pass 2 — Hardening and robustness

### CB-1339 — Incomplete fix of CB-1325: the cumulative selective-raster budget turns valid SVG/PDF exports into hard errors instead of degrading
- **Severity:** `P2`
- **Location:** `crates/render/src/selective_layer.rs:20,262-273` (`MAX_SELECTIVE_RASTER_TOTAL_PIXELS`, `validate_selective_raster_layers`), `crates/pdf/src/writer/mod.rs:307-320`, `crates/chart-core/src/xy/series.rs:1027`
- **Evidence:** The per-scene cumulative budget equals the single-image limit (`MAX_RASTER_PIXELS`, about 67 Mpx), and exceeding it returns `RenderError::InvalidTarget` / `PdfError::ResourceLimit` with no lower-DPI retry or vector fallback. `rasterize_layers` defaults to `true`, and each dense XY series records its layer with `bounds_pt = clip` (the whole plot rectangle), so overlapping layers each count the full plot area.
- **Trigger / Impact:** Figures that exported before `08a1399f` now fail: e.g., a ~360×270 pt XY plot at the default 300 dpi with ~40 series of ≥5,000 points, the same plot at `raster_layer_dpi` 600 with ~10 such series, or a poster-sized plot with three dense series. SVG/PDF export fails outright for scientifically valid figures.
- **Suggested Fix:** When the cumulative total exceeds the budget, scale every layer's DPI by `sqrt(budget / total)` (or emit remaining layers as vectors) instead of failing; optionally merge layers that share bounds. Keep the hard error for the layer-count cap only.

##### Pass 3 — Performance

### CB-1340 — PDF image registry hashes every raster twice per registration and ignores the cached `content_hash`
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/images.rs:170-171` (`PdfImageRegistry::register_inner`), `crates/chart-core/src/scene.rs:372` (`SceneRasterImage::content_hash`)
- **Evidence:** `let rgba_hash1 = fnv1a_64(&raster.rgba); let rgba_hash2 = fnv1a_64_salted(&raster.rgba);` runs on every `register`/`register_ephemeral` call — two byte-wise passes over buffers up to 64 MiB — even for borrowed images whose dedupe compares bytes directly and never reads `rgba_hash2`. `08a1399f` added a lazily cached `content_hash()` that this path does not use.
- **Trigger / Impact:** Multi-page PDFs embedding the same large raster, or many rasters, re-hash the full RGBA twice per occurrence.
- **Suggested Fix:** Use `raster.content_hash()` for the bucket key and compute the salted hash only when `borrowed_rgba.is_none()`.

### CB-1341 — Raster export preflight rebuilds a full `ExportTypography` on every refresh and ignores the session's export typography
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/dialogs_canvas/mod.rs:698-711` (`refresh_preflight`), `crates/text/src/shaping/export_typography.rs:99` (`ExportTypography::global_default`)
- **Evidence:** `let typography = curvebook_text::ExportTypography::default();` re-parses the bundled faces and scans `CURVEBOOK_FONTS_DIR` on the UI thread on each raster preflight refresh, while `ExportTypography::global_default()` already caches the same value. The preflight also measures text with the default typography rather than the typography the export will use (custom fonts, fallbacks disabled).
- **Trigger / Impact:** Each raster-format preset change or preflight refresh pays font loading on the UI thread, and raster text-size checks can disagree with the exported figure.
- **Suggested Fix:** Use the session's export typography, falling back to `ExportTypography::global_default()`.

##### Pass 4 — Simplification and maintainability

### CB-1342 — Extracted stats crates carry test-only copies of the analysis dispatcher that production never calls
- **Severity:** `P3`
- **Location:** `crates/stats-categorical/src/lib.rs:23-57`, `crates/stats-regression/src/lib.rs:22-55`, `crates/stats-multivariate/src/lib.rs:21-49`, `crates/stats-power/src/lib.rs:27-34`, `crates/stats-survival/src/lib.rs:20-57`; canonical dispatcher `crates/stats/src/lib.rs:100-176` (`run_analysis_cancellable`)
- **Evidence:** Each new crate repeats the shipped dispatcher's pre-cancel check, `common::enforce_summary_mode_matrix`, a copy of its `AnalysisKind` match arms, and `common::finalize_result_sheet`. `curvebook_stats::run_analysis_cancellable` keeps its own arms (e.g., `AnalysisKind::Survival(s) => survival::run_survival_analysis(...)`) and never delegates. `git grep` finds callers only in each crate's `tests/core_suite/`. `stats-survival` also adds a redundant `run_survival_analysis` alias.
- **Trigger / Impact:** The relocated D1 integration suites exercise these test-only copies, not the shipped dispatcher, so a change to the shipped summary-mode exemptions, cancellation mapping, or finalize step is not caught. Copy-pasted match arms contradict AGENTS.md "Data over code" and "Anti-bloat".
- **Suggested Fix:** Make `run_analysis_cancellable` delegate each family to the crate-level dispatcher (one arm per family), or delete the crate dispatchers and have the test helpers call the per-analysis `run_*` functions.

### CB-1343 — Mirror oracle: the competing-risks log-log CI test re-implements the production formula
- **Severity:** `P3`
- **Location:** `crates/stats-survival/src/competing_risks_tests.rs:12-23` (`cif_pointwise_ci_matches_wald_and_choudhury_log_log_and_handles_boundaries`), `crates/stats-survival/src/competing_risks.rs:169-179` (`cif_pointwise_ci`)
- **Evidence:** The test computes expectations with the same expressions as the implementation (`se_ll = se / (one_minus * (-one_minus.ln()))`, `1.0 - one_minus.powf((-z * se_ll).exp())`). The code comment claims agreement with `survival::survfit(conf.type = "log-log")` on `1 - I`, but no independent value is checked (pitfall #8).
- **Trigger / Impact:** A wrong transform or orientation (e.g., log-log on `I` instead of `1 - I`) still passes; the test kills mutants without validating the interval.
- **Suggested Fix:** Replace the in-test formula with a pinned value in `tests/oracles/*.json` generated by R for `cif = 0.4, se = 0.06`.

### CB-1344 — Symlog/asinh round-trip test documents a relative tolerance but applies an absolute `1e-13` below `|u| = 1`, so its subnormal cases cannot fail
- **Severity:** `P3`
- **Location:** `crates/math/src/lib.rs:545-601` (`symlog10_and_asinh_roundtrip_and_edge_cases`, tolerance at line 598)
- **Evidence:** The comment promises a "documented relative tolerance … across ~600 orders of magnitude (`5e-324` to `1e308`)", but the code uses `let tol = 1e-13 * u.abs().max(1.0);`. For `Symlog10 { linthresh: 1.0 }` and `u = 5e-324`, `t` underflows to `0.0` and `inverse(0) = 0`, which passes `|0 - 5e-324| <= 1e-13`.
- **Trigger / Impact:** Regressions in the linear-core or subnormal branches that return any value within `1e-13` of `u` (including collapse to zero) pass, and the test documents a precision guarantee that does not hold. The mpmath JSON oracle in `d1_axis_scales.rs` does use relative tolerances, which limits the gap to the inline cases.
- **Suggested Fix:** Use `(u_back - u).abs() <= 1e-13 * u.abs()`, and assert `t == 0` explicitly (documenting non-invertibility) where the transform underflows.

### CB-1345 — Mutation-kill tests assert wiring only, and the symlog colour-bar test mirrors private layout instead of comparing with the axis
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus_tests.rs:46` and `crates/stats-multivariate/src/multivariate/mice.rs:729` (`is_cancelled_observes_atomic_cancel_flag`, duplicated), `crates/stats/src/pvalue_stack.rs:716` (`column_source_is_categorical_reflects_source_flag_for_grid_and_single_col`), `crates/chart/tests/chart_suite/colorbar_and_colormaps.rs:416-481` (`symlog10_colorbar_and_axis_place_ticks_at_identical_normalized_positions`)
- **Evidence:** `is_cancelled` is `flag.is_some_and(|f| f.load(Ordering::Relaxed))` and the same test is copied into two modules; `ColumnSource::is_categorical` returns a stored field. The colour-bar test never reads the rendered Y-axis ticks: it compares colour-bar labels with `AxisScale::normalize_in_domain` (the same `symlog10_transform`) and hard-codes `draw_colorbar`'s private label offset `4.0 * t_axis * (2.0 - t_axis)` (line 473).
- **Trigger / Impact:** These tests cannot catch a real defect (AGENTS.md "Earn every test"); the colour-bar test breaks on cosmetic label-placement changes yet passes if axis and colour bar disagree for another reason.
- **Suggested Fix:** Delete the wiring tests and cover cancellation through a real cancellable run; compare colour-bar tick fractions with the rendered Y-axis tick fractions from the same scene and drop the copied offset formula.

### CB-1346 — Wave 2 duplicated the hostile-ZIP and `.pzfx` test builders verbatim into the new format crates
- **Severity:** `P3`
- **Location:** `crates/format-archive/tests/common/external_archive_builder.rs`, `crates/format-pzfx/tests/common/pzfx_builder.rs`, `crates/format-archive/tests/common/mod.rs:22,72,117` (`RawZipEntry`, `build_raw_zip`, `encode_rgba_png`), `crates/format-pzfx/tests/common/mod.rs:21` (`encode_rgba_png`); originals in `crates/format/tests/common/`
- **Evidence:** `external_archive_builder.rs` is byte-identical to the `crates/format` copy and `pzfx_builder.rs` differs only in one `use` line; both copies remain in use. `RawZipEntry`/`build_raw_zip` also remain in `crates/format/tests/common/mod.rs:107,157`, and `encode_rgba_png` exists three times.
- **Trigger / Impact:** A fix to the hostile-ZIP generator (header fields, data-descriptor flags, CRC overrides) lands in one copy only, so the crates' hardening suites silently test different malformed inputs.
- **Suggested Fix:** Move the builders into `curvebook-testkit` (or a dev-only module of the lowest owning crate) and delete the copies.

### CB-1347 — Unused or misplaced dependencies left behind by the format and transform extractions
- **Severity:** `P3`
- **Location:** `crates/format/Cargo.toml:16-18` (`quick-xml`, `curvebook-math`, `curvebook-palette`), `crates/transform-core/Cargo.toml:17` (`serde`), `crates/transform-formula/Cargo.toml:18` (`serde`)
- **Evidence:** After Wave 2, `crates/format` references neither `quick_xml` nor `curvebook_math` anywhere, and uses `curvebook_palette` only in three integration-test files (so it belongs in `[dev-dependencies]`). Neither `transform-core` nor `transform-formula` uses `serde` in `src/` or `tests/`.
- **Trigger / Impact:** The manifests overstate the dependency graph that `xtask layers` reasons about, add needless compile edges, and would hide a future layering violation.
- **Suggested Fix:** Remove the four unused entries and move `curvebook-palette` to `[dev-dependencies]` of `crates/format`.

### CB-1348 — New format crates describe themselves as "OS-free" while performing filesystem I/O
- **Severity:** `P3`
- **Location:** `crates/format-core/src/lib.rs:4`, `crates/format-pzfx/src/lib.rs:3`, `crates/format-xlsx/src/lib.rs:3`; I/O at `crates/format-core/src/archive/mod.rs:148-161` (`ensure_parent_dir_exists`, `write_atomic_creating_parents`) and `crates/format-pzfx/src/export.rs:730` (`export_pzfx_file`)
- **Evidence:** The crate docs say "Layer L3 OS-free … format crate", yet `format-core` calls `std::fs::create_dir_all` and exports project open/save helpers, and `format-pzfx` writes to disk through `write_atomic_creating_parents`. AGENTS.md's OS-free list does not include the format crates.
- **Trigger / Impact:** Contributors relying on the label may treat these crates as host-I/O-free when placing sandbox-sensitive code or reasoning about headless/WASM use.
- **Suggested Fix:** Drop "OS-free" from the three crate docs, or move the path-based helpers into `crates/format` or `curvebook-platform`.

### CB-1349 — `resolve_selective_raster_layers` duplicates its `_with_renderer` variant instead of delegating
- **Severity:** `P3`
- **Location:** `crates/render/src/selective_layer.rs:286-305,311-328`
- **Evidence:** Both functions repeat validation, the empty check, the rasterize loop, and the push line for line; the only difference is `let mut renderer = SceneRenderer::new();`.
- **Trigger / Impact:** Budget or ordering fixes must be applied twice and can drift.
- **Suggested Fix:** Implement `resolve_selective_raster_layers` as `resolve_selective_raster_layers_with_renderer(&mut SceneRenderer::new(), scene, override_dpi, typography)`.

### CB-1350 — Direct-label contrast helpers duplicate the palette WCAG functions and capture another function's doc comment
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/direct_labels.rs:112-162` (`relative_luminance`, `contrast_ratio`, `ensure_direct_label_contrast`, `try_place_and_render_direct_labels`)
- **Evidence:** The new private `relative_luminance` and `contrast_ratio` re-implement `Rgba8::relative_luminance` and `Rgba8::contrast_ratio` (`crates/palette/src/space.rs:109,116`), which `chart-core` already depends on. They were inserted between the `///` docs of `try_place_and_render_direct_labels` and its signature, so those docs now attach to `relative_luminance` and the placement function has none.
- **Trigger / Impact:** Two WCAG implementations that can drift, and misleading rustdoc.
- **Suggested Fix:** Delete the local helpers, call `color.contrast_ratio(bg)`, and move `ensure_direct_label_contrast` above the doc block.

### CB-1351 — `crates/chart-core` missing from the citations gate's oracle-scan list after the extraction
- **Severity:** `P3`
- **Location:** `xtask/src/citations/mod.rs:34-51` (`ORACLE_CRATE_DIRS`), consumed by `xtask/src/citations/oracles.rs:107`
- **Evidence:** `36cbbba6` moved the in-crate chart test modules (`scene_tests.rs`, `column_grouped/tests.rs`, `brackets_cld_tests.rs`, `xy/tests.rs`, inline `curve_geom` tests) into `crates/chart-core/src` and updated `design_tokens.rs` and `layers/deps.rs`, but `ORACLE_CRATE_DIRS` still lists only `"crates/chart"`.
- **Trigger / Impact:** New unannotated magic-float assertions in chart-core tests (pitfall #8) pass `cargo xtask citations`; the gate's coverage dropped without a decision.
- **Suggested Fix:** Add `"crates/chart-core"` to `ORACLE_CRATE_DIRS`.

#### Area: statistics — ANOVA, CLD, multiplicity, multivariate, contingency, replicate fits

##### Pass 1 — Bugs and unintended behaviour

### CB-1352 — Trimmed-means Yuen post-hoc runs a Studentized-maximum-modulus procedure but labels it Tukey / Games–Howell / Dunnett / Newman–Keuls / Duncan
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/sheet/one_way/multiplicity.rs:818-893` (`append_trimmed_means_multiplicity`), `crates/stats-anova/src/posthoc/families.rs:305-345` (`compare_independent_contrast_family_with_memo`), `crates/stats-anova/src/posthoc/families.rs:39-54` (`effective_multiplicity_spec_for_tab`), `crates/stats/src/cld.rs:698-715` (`describe_cld_source`)
- **Evidence:** Every non-Scheffé procedure on Yuen contrasts is routed into `compare_independent_contrast_family`, where `TukeyKramer | GamesHowell | DunnettT3 | Dunnett { .. }` all compute `crit_memo.batch_max_sf(m, 2, …)` — the Studentized maximum modulus over `m` independent pairs (Dunnett's T3) — and `NewmanKeuls`/`Duncan` run a step-down SMM. `effective_multiplicity_spec_for_tab` remaps only Welch and rank methods, so the tab's correction footnote and `describe_cld_source` print the requested procedure name. The `IncompatibleAnalysisSpec` text lists no Tukey/Newman–Keuls/Duncan, yet those methods are accepted.
- **Trigger / Impact:** Trimmed-means ANOVA with `TukeyHsd`, `GamesHowell`, `Dunnett`, `NewmanKeuls`, or `Duncan` reports adjusted P values, CIs, and CLD letters from a T3/step-down SMM computation while the tab, CLD caption, and figure credit a different procedure; for `k >= 3` the P values differ from the named method (pitfall #10).
- **Suggested Fix:** For `TrimmedMeansAnova`, map those procedures to `DunnettT3` (the SMM that actually runs) or reject them, and record the mapping in `effective_multiplicity_spec_for_tab`, `describe_cld_source`, and a fallback footnote/checklist item as `append_welch_multiplicity` does.

### CB-1353 — Incomplete fix of CB-1306: methods report omits the Yuen trimmed-mean post-hoc comparisons that now run by default
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe_groups/anova.rs:259` (`append_one_way_posthoc_runs`, `OneWayMethod::TrimmedMeansAnova => {}`)
- **Evidence:** `2650034f` made `TrimmedMeansAnova` run Holm-adjusted pairwise Yuen contrasts by default (and any requested FWER/FDR method), but the methods-report post-hoc dispatcher still has an empty arm for it, so the Methods text describes only the omnibus test while the results section counts the pairwise comparisons.
- **Trigger / Impact:** Every Trimmed-means ANOVA report, including the default spec, omits that pairwise Yuen tests with Welch-type df and a named correction were performed, although the result sheet reports adjusted P values.
- **Suggested Fix:** Add a `TrimmedMeansAnova` arm describing the Yuen (1974) / Wilcox (2017) pairwise contrasts and the correction that actually ran (after the CB-1352 mapping), with a methods-report test.

### CB-1354 — R×C Fisher exact fails for `50,000 < N <= 1,000,000` but silently falls back to chi-square above `1,000,000`
- **Severity:** `P2`
- **Location:** `crates/stats-categorical/src/categorical/sheet.rs:121-137` (`resolve_contingency_primary`), `crates/stats-categorical/src/categorical/contingency.rs:46-49,650,1009-1017`
- **Evidence:** The new large-N fallback uses one threshold, `FISHER_AUTO_CHI_SQUARE_FALLBACK_MAX_TOTAL = 1_000_000`, for every table shape. For R×C tables, `fisher_exact_p` is `None` once `total > FISHER_RXC_ANALYZE_MAX_TOTAL` (20,000), and the subsequent exact call returns `Err(fisher_exact_max_total)` for `total > FISHER_RXC_MAX_TOTAL` (50,000); the fallback branch is only taken above one million.
- **Trigger / Impact:** A 3×3 `FisherExact` table with `N = 100,000` fails the analysis, while the same table scaled to `N = 2,000,000` succeeds via "Pearson chi-square (Fisher large-N fallback)". Behaviour is non-monotonic in `N`, and R34.15's fallback misses the R×C range where Fisher actually fails.
- **Suggested Fix:** Use a shape-dependent threshold (fall back above `FISHER_RXC_MAX_TOTAL` for non-2×2 tables, above `1_000_000` for 2×2), keep the note and `p_value_method` stamping, and add a boundary test at `50,001`.

### CB-1355 — CB-1316 fix counts asymptotic Spearman pairs as "exact test(s)" in the partial-unreachable note
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/sheet/mod.rs:150-155`, `crates/stats-core/src/exact_min_p.rs:368-376` (`build_family_unreachable_alpha_note`)
- **Evidence:** The fix passes the whole `adj_mins` family (asymptotic pairs entered as `0.0`) so `total` becomes the full matrix, but the message reads "`{unreachable_count} of {total} exact test(s)`". The new test asserts "2 of 3 exact test(s)" when only two of the three pairs are exact.
- **Trigger / Impact:** Mixed exact/asymptotic Spearman matrices carry a footnote and checklist item that misstate the number of exact tests.
- **Suggested Fix:** Pass the exact-pair count separately or reword to "pairwise test(s) (exact for n <= 9)", and update the test expectation.

##### Pass 2 — Hardening and robustness

### CB-1356 — Incomplete fix of CB-1273: `delta_e2000` still returns `NaN` for chroma above about `1.34e154`
- **Severity:** `P3`
- **Location:** `crates/testkit/src/render_parity.rs:144-158` (`delta_e2000`)
- **Evidence:** The fix guards only the `C^7` ratio. `let c_prod = c1_prime * c2_prime;` still overflows to `+inf` once `C' > sqrt(f64::MAX)`, so with equal hues `2.0 * c_prod.sqrt() * sin(0)` is `inf * 0 = NaN`, contradicting the documented contract (NaN only for non-finite inputs). The new test only uses `1e50`.
- **Trigger / Impact:** `delta_e2000([50.0, 1e200, 0.0], [50.0, 1e200, 0.0])` returns `NaN` instead of `0.0` (test-only utility).
- **Suggested Fix:** Compute `c1_prime.sqrt() * c2_prime.sqrt()` instead of `c_prod.sqrt()` and add a `1e200` case.

##### Pass 4 — Simplification and maintainability

### CB-1357 — Executed-post-hoc mapping duplicated between `describe_cld_source` and `effective_multiplicity_spec_for_tab`
- **Severity:** `P3`
- **Location:** `crates/stats/src/cld.rs:698-715` (`describe_cld_source`), `crates/stats-anova/src/posthoc/families.rs:39-54` (`effective_multiplicity_spec_for_tab`)
- **Evidence:** The CB-1257 fix re-implements the rank→Dunn and Welch+Tukey/NK/Duncan→Games–Howell mapping in `cld.rs` instead of sharing the (private) stats-anova function; both copies already miss the trimmed-means mapping (CB-1352).
- **Trigger / Impact:** Any new runtime fallback must be added in two crates, or the CLD caption and the multiplicity tab disagree about which test ran.
- **Suggested Fix:** Move the mapping onto `OneWayAnovaSpec` in `curvebook-doc` (e.g., `executed_multiplicity_method()`) and call it from both sites.

### CB-1358 — Relocated multiplicity tests were copied rather than moved, leaving weaker duplicates in the owning crate
- **Severity:** `P3`
- **Location:** `crates/stats-core/tests/core_suite/multiplicity.rs:45,151,204`, `crates/stats/tests/core_suite/multiplicity.rs:46,216,294`
- **Evidence:** `139d4968` added stats-core copies (`bky_2006_def6_and_r_padjust_oracles`, `multiplicity_zero_variance_and_nan_preservation`, `bky_sub_1e6_welch_posthoc_scaling_and_scalar_studentized_range_sf`) of tests it left in `crates/stats` (`audit_40_81_…`, `audit_r1_s02_07_zero_variance_posthoc_and_bky_edge`, `multiplicity_aud05_08_09_…`). The stats-core zero-variance copy drops TukeyKramer, Bonferroni, Dunnett, DunnettT3, GamesHowell, and NewmanKeuls from its loop.
- **Trigger / Impact:** The copies drift independently, the owning crate has weaker zero-variance coverage than the leftover `audit_*`-named copy, and deleting the old copies as "already moved" would silently lose that coverage.
- **Suggested Fix:** Restore the full procedure list in the stats-core zero-variance loop, delete the `crates/stats` copies, and drop the `audit_*` naming.

#### Area: engine, MCP, CLI, path policy, control protocol

##### Pass 1 — Bugs and unintended behaviour

### CB-1359 — Incomplete fix of CB-1259: the default user equation library splits in two under disjoint `SplitRoots` (save/delete use the write root, list/get/fit use the read root)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit/mod.rs:231-290` (`resolve_user_equation_library_for_read`, `resolve_user_equation_library_with_direction`), `crates/engine/src/cmd/analysis/regression_fit/mod.rs:431`, `crates/engine/src/cmd/analysis/regression_fit/overrides.rs:211`, `crates/engine/src/services/equation_library.rs:261-266` (`load_store`, `load_store_with_direction`)
- **Evidence:** With `dir` omitted, `is_write` selects `roots.write.first()` for save/delete/clone and `roots.read.first()` for list/get and for fit shorthand and `reconcile_updated_nonlinear_equation_id` (both via `resolve_user_equation_library_for_read(path_policy, None)`). Saves therefore persist `<write_root>/user_equations.json` while reads load `<read_root>/user_equations.json`.
- **Trigger / Impact:** With `--automation-read-root /raw --automation-write-root /out`, `fit.saveUserEquation {id: "myeq"}` succeeds but `fit.listUserEquations`/`fit.getUserEquation` do not see it, a fit naming `user:myeq` cannot resolve it, and deleting an equation listed from `/raw` returns `deleted: false`. The `PathEscape` from CB-1259 is gone, but the library is silently split.
- **Suggested Fix:** Use one store location for both directions under `SplitRoots` (or let reads fall back to / merge the write-root store) and add a save → list → get round-trip test under disjoint roots.

### CB-1360 — `explicit_spec_column_indices` treats factor-level control indices (factorial ANOVA, ANCOVA) as table column indices behind a wildcard arm
- **Severity:** `P3`
- **Location:** `crates/doc/src/result/scope.rs:125-150` (`explicit_spec_column_indices`), consumed by `crates/methods-report/src/accounting.rs:361-412` (`format_exclusion_reasons_sentence`, `resolve_exclusion_counts`)
- **Evidence:** The CB-1253 fix adds `multiplicity.effective_control_column()` to the analysed columns for `FactorialAnova` and `Ancova`, but there it is a factor-level / group-level index (the methods report labels it from `row_titles`, and post-hoc code uses it as a level index). The match ends in `_ => {}` inside a scope helper (pitfall #18).
- **Trigger / Impact:** A grouped two-way ANOVA with `selected_data_sets: [1, 2]` and a Dunnett control on row level 0 reports analysed columns `[0, 1, 2]`, so exclusions in the unanalysed data set 0 appear in the methods report's "exclusion reasons by group" and documented-exclusion counts. Statistics are unaffected; the fingerprint over-hashes harmlessly.
- **Suggested Fix:** Add the control index only where it is a column index (one-way/RM ANOVA, nested, Kaplan–Meier cohorts) and replace the wildcard with an exhaustive match.

##### Pass 2 — Hardening and robustness

### CB-1361 — No-follow reader rejects every Windows reparse-point file, not only symlinks and mount points
- **Severity:** `P2`
- **Location:** `crates/platform/src/fs/read.rs:151-196` (`open_no_follow_regular_file`), `crates/platform/src/private_fs/mod.rs:468-475` (`is_unsafe_symlink_or_reparse`); consumers include `crates/ui-egui/src/egui_shell/welcome_hub/recent_summary.rs:538-547`, the user equation store, and the embedded-preview thumbnail open
- **Evidence:** `1717c6ed` replaced the `is_symlink()` pre-check with `is_unsafe_symlink_or_reparse`, which on Windows rejects any file with `FILE_ATTRIBUTE_REPARSE_POINT`, and re-checks the handle opened with `FILE_FLAG_OPEN_REPARSE_POINT`. Reparse points that are not name surrogates (cloud-file placeholders, deduplicated files) are rejected as unsafe along with symlinks.
- **Trigger / Impact:** On Windows, where a project folder is synced by a cloud-file provider (or stored on a deduplicated volume) and the reparse attribute is exposed to the process, recent-project cards degrade to `file_available: false` with no counts or thumbnail, embedded-preview thumbnails fail, and a user equation store in that folder cannot be read.
- **Suggested Fix:** Reject only name-surrogate reparse tags (symlink, mount point) and do not open non-surrogate reparse files with `FILE_FLAG_OPEN_REPARSE_POINT`.

### CB-1362 — Incomplete fix of CB-1269: `curvebook-cli thumbnail` fallback re-opens the input with a symlink-following read after the up-front check
- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/cmd_thumbnail.rs:120-137` (`run_thumbnail`), `crates/engine/src/services/formats.rs:247-252` (`read_regular_file_for_import`)
- **Evidence:** `1717c6ed` made only the embedded-preview fast path open without following symlinks. For `.pzfx` inputs or archives without `preview.png`, the fallback calls `load_project_from_path_with_xlsx_options`, which reads through `curvebook_platform::fs::read_regular_file_bytes` (symlink-following) after `validate_regular_input_file` checked `symlink_metadata`.
- **Trigger / Impact:** The same check-then-open race described by CB-1269: swapping `in.pzfx` for a symlink between the check and the read makes the OS thumbnailer read and parse the link target.
- **Suggested Fix:** Read the fallback input once through the no-follow reader and pass the bytes to the loader.

##### Pass 4 — Simplification and maintainability

### CB-1363 — New catalog IDs `file.saveAs` / `file.openUnpackedDir` differ from the IDs the menu bar and shortcuts emit, duplicated across hard-coded lists
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/menus/ui_commands.rs:1177-1195`, `crates/ui-egui/src/menus/menu_bar.rs:112-116,240`, `crates/ui-egui/src/menus/shortcuts.rs:141,734`, `crates/ui-egui/src/menus/mod.rs:34-39,108-112`, `crates/ui-egui/src/menus/tooltips.rs:215-216`
- **Evidence:** `UI_COMMANDS` and the MCP catalog gain `file.saveAs` (with an empty shortcut) and `file.openUnpackedDir`, while the File menu, tooltips, and the `Cmd+Shift+S` binding emit `file.save_as` / `file.open_unpacked_dir`, which are not in `UI_COMMANDS`. Both spellings are then added to several hard-coded match lists (native-dialog trigger, desktop-host dispatch, routing, `command_needs_more_input`, `DESKTOP_HOST_ROUTED_COMMANDS`).
- **Trigger / Impact:** The MCP catalog advertises Save As with no shortcut under an ID the menu never emits, and any future list that misses one spelling silently breaks that entry point.
- **Suggested Fix:** Keep one canonical ID with the real shortcut and map the other spelling once through `COMMAND_ALIASES`.

### CB-1364 — `tasks/result` duplicates `tasks/get`'s session-commit and conflict logic and drops the typed conflict payload
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/tasks.rs:515-570` (`get_task_result`) vs `crates/mcp/src/protocol/tasks.rs:376-448` (`get_task`)
- **Evidence:** The new handler copy-pastes the `PendingCommit` enum, generation check, `updated_session.take()`, conflict-to-`Failed` rewrite, and `install_session` / `queue_resources_list_changed` sequence, and on conflict returns bare `ERR_INTERNAL_ERROR` text instead of the structured `error_payload` that `tasks/get` returns.
- **Trigger / Impact:** The session-commit path that pitfall #24 requires to stay single-sourced now has two copies; a locking or generation fix to one can miss the other, and `tasks/result` clients lose the typed conflict error.
- **Suggested Fix:** Extract a shared commit helper used by both handlers and keep `error_payload` in the `tasks/result` error data.

### CB-1365 — Batch schema hard-codes the raster dimension cap separately from `curvebook_render::MAX_RASTER_DIM_PX`
- **Severity:** `P3`
- **Location:** `crates/format/src/schemas.rs:32,256` (`MAX_BATCH_RASTER_DIM_PX`), `crates/render/src/rasterizer/mod.rs:24` (`MAX_RASTER_DIM_PX`), `apps/curvebook-cli/src/cmd_run_batch/manifest.rs:247-248`, `apps/curvebook-cli/src/cmd_convert.rs:880-893`
- **Evidence:** The published `width_px`/`height_px` maximum comes from a private literal `16_384`, while the CLI parsers enforce `curvebook_render::MAX_RASTER_DIM_PX`. `cargo xtask schemas --check` compares generated against committed schema only, so drift from the render constant is not caught.
- **Trigger / Impact:** Changing the render cap makes the published batch schema disagree with what the CLI accepts.
- **Suggested Fix:** Derive the schema bound from the shared render constant (or a constant both crates import).

### CB-1366 — Methods-report crate re-implements the engine's source-sheet resolver instead of sharing it
- **Severity:** `P3`
- **Location:** `crates/methods-report/src/lib.rs:222-239` (`resolve_source_data_sheet`) vs `crates/engine/src/cmd/graph/helpers.rs:129-158` (`resolve_source_data_sheet_slices`)
- **Evidence:** Before the extraction the methods report delegated to the engine resolver; the extraction pasted a second copy of the same upstream walk (data sheet → result `analyzable_data` → `source_sheet_id`, with cycle guard and `Failed` cut-off) instead of moving it to a shared crate.
- **Trigger / Impact:** A future change to source-table resolution can make the methods report describe a different table than the engine analysed.
- **Suggested Fix:** Move the resolver into `curvebook-doc` and call it from the engine, methods report, and other copies.

### CB-1367 — `impl From<MonteCarloExecError> for EngineError` is never used and duplicates the mapping hard-coded in `recompute_result_sheet`
- **Severity:** `P3`
- **Location:** `crates/engine/src/error.rs:644-652`, `crates/engine/src/dag/recalc.rs:729-733`
- **Evidence:** No call site converts through the impl; `recalc.rs` matches `MonteCarloExecError::{Cancelled, Domain}` and rebuilds the `Cancelled` / `SolverFailed` errors itself. The extraction also changed the cancelled variant to carry a `String`, so a downstream cancellation no longer carries the original error's code details.
- **Trigger / Impact:** Two mappings to keep in sync, one of them dead.
- **Suggested Fix:** Use `EngineError::from` in `recalc.rs`, or delete the impl.

#### Area: desktop host, OS layer, i18n crate, xtask, CI, packaging

##### Pass 1 — Bugs and unintended behaviour

### CB-1368 — Incomplete fix of CB-1256: the device-loss close bypass checks only the window being closed, then closes the whole application
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window.rs:882-901` (`handle_close_request`), `apps/curvebook/src/gui_window.rs:700-704` (`finish_exit`)
- **Evidence:** With `device_lost_recovered` set, `handle_close_request` flushes the pending studio edit and checks `!has_unsaved_changes() || is_journal_checkpoint_current() || matches!(checkpoint_recovery_journal(), Ok(true))` for `window_id` only, then sets `close_confirmed = true`, which closes the root viewport holding every logical window. `finish_exit` then runs `close_clean_windows_force()` without flushing other windows' pending studio edits or checking that dirty windows were journaled. The normal path closes one logical window at a time.
- **Trigger / Impact:** With two windows and journals unavailable (`CURVEBOOK_NO_PREFS=1` or journal init failure), a GPU device loss while both are clean arms the bypass; the user then edits window B, focuses clean window A, and closes it. The process exits and B's edits are lost without a prompt. A buffered studio edit in B is lost even when B has a journal.
- **Suggested Fix:** In the bypass branch, flush and run the recovered check over every `runtime.window_ids()` (as `poll_pending_graphics_errors` does), and fall through to the per-window close flow if any window is dirty and not journaled.

### CB-1369 — Incomplete fix of CB-1255: the worker commit restores a stale `file_path`, fingerprint, and `dirty` state after a live-control save made while the task ran
- **Severity:** `P2`
- **Location:** `crates/engine/src/recovery.rs:300-312` (`Session::commit_worker_session_with_journal`), `crates/ui-egui/src/lib.rs:1426` (`UiApp::commit_background_command_outcome`), `crates/engine/src/cmd/project/io.rs:734-752` (`exec_project_save`), `apps/curvebook/src/live_control/ui_dispatch.rs:205-215` (`dispatch_single_live_request`)
- **Evidence:** The divergence check compares only `mutation_seq` and `session_id`. `exec_project_save` calls `mark_saved_clean_with_fingerprint` and returns `CommandOutcome::read_only`, so a save advances neither. The GUI menu and intent paths block `project.save` during a background task, but live-control frames are dispatched every frame with no `has_active_background_task_on` gate. On completion the commit copies the worker's `file_path`, `file_fingerprint`, `dirty`, and `clean_epoch` — captured when the task started — over the live session.
- **Trigger / Impact:** Start `fit.*` or `analysis.run` in the GUI and have a `--control` client run `project.save {path}` before it finishes. After the commit an untitled document loses its new path (the next Save prompts Save As), and a file-backed document keeps a stale fingerprint, so the next save reports a false external-modification conflict.
- **Suggested Fix:** For detached-history workers copy back only document/result state and keep the live path, fingerprint, and clean epoch; also gate live-control mutating/save commands on an active background task, or include a save/clean epoch in the divergence check.

##### Pass 2 — Hardening and robustness

### CB-1370 — Per-user build slots default to `$XDG_RUNTIME_DIR`, placing multi-GB Cargo target directories on a small tmpfs that is cleared at logout
- **Severity:** `P2`
- **Location:** `xtask/src/slot_lock.rs:172-190` (`resolve_unix_slot_root_with_env`), consumed by `xtask/src/ci_quick.rs:81-99`
- **Evidence:** When `XDG_RUNTIME_DIR` passes the ownership/mode checks, slot target directories become `$XDG_RUNTIME_DIR/curvebook-slots/cb-slot-<k>`, and `ci quick` passes them as `CARGO_TARGET_DIR` to `cargo clippy --all-targets` and `cargo test`. On systemd/logind Linux this is `/run/user/<uid>`, a tmpfs capped by default at a fraction of RAM and removed when the user's last session ends. The slot docs (`AGENTS.md`, `docs/ci.md`, `docs/pitfalls-engineering.md`) still describe `/tmp/cb-slot-1..3`.
- **Trigger / Impact:** `cargo xtask ci quick` on a Linux workstation without `CARGO_TARGET_DIR` exhausts the runtime tmpfs (ENOSPC) or consumes RAM-backed space, and loses the build cache at every logout. macOS and hosts without `XDG_RUNTIME_DIR` use `/tmp/cb-slots-<uid>` and are unaffected.
- **Suggested Fix:** Keep the lock files in the private runtime directory but place target directories under a disk-backed per-user root (`/tmp/cb-slots-<uid>` or `$XDG_CACHE_HOME/curvebook-slots`), and update the slot docs.

### CB-1371 — Workflow path filters and mutation-test scope were not updated for code moved by the crate extractions, so CI silently skips it
- **Severity:** `P2`
- **Location:** `.github/workflows/mutants.yml:59-62`, `.github/workflows/export-parity.yml:16,30`, `.github/workflows/windows-paths.yml:14`, `.github/workflows/pages.yml:43,45`, `.github/workflows/search-deploy.yml:81,83`
- **Evidence:** The weekly mutants diff covers only `crates/{math,stats,fit,transform}/src`, although the extractions moved large numerical modules into `crates/stats-*`, `crates/fit-models`, and `crates/transform-*`. `export-parity.yml` filters on `crates/format/src/ooxml/**`, which no longer exists (now `crates/format-xlsx/src/ooxml`). `windows-paths.yml` filters on `crates/format/src/**`, but the unpacked-archive confinement code now lives in `crates/format-core`. `pages.yml` and `search-deploy.yml` watch `crates/stats/src/power/**` (now `crates/stats-power`) and `crates/ui-egui/src/i18n/**` (the catalog is now in `crates/i18n`).
- **Trigger / Impact:** Numerical edits in the new crates get no weekly diff mutation testing (the pitfall #19 boundary guard), OOXML export edits skip export parity, `format-core` archive edits skip Windows path coverage, and catalog or power-doc edits do not redeploy Pages or search.
- **Suggested Fix:** Widen each filter (`crates/stats*/src`, `crates/fit*/src`, `crates/transform*/src`, `crates/format-xlsx/src/ooxml/**`, `crates/format-core/src/**`, `crates/stats-power/src/**`, `crates/i18n/**`), and optionally make `cargo xtask workflows` fail on `paths:` entries that match no tracked file.

##### Pass 4 — Simplification and maintainability

### CB-1372 — Late in-process SoftwareGl re-exec still runs after the instance guards are live
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window/scale_and_app.rs:954-964`, `apps/curvebook/src/main.rs:329-332` (`maybe_reexec_for_software_gl_before_guards`)
- **Evidence:** The CB-1317 fix added an early re-exec before `PrimaryInstanceGuard` and `live_guards` are created but kept the original `should_reexec_for_software_gl` → `reexec_current_exe_with_env` block, which runs after the guards are live and reloads the GPU startup sentinel independently.
- **Trigger / Impact:** If a peer instance changes the sentinel between the two loads, the late re-exec can still fire and leave a stale `instance.json`; the duplicated logic also sits in a file near the source-size ceiling.
- **Suggested Fix:** Delete the late block (or reduce it to a diagnostic log) and pass the early decision through.

### CB-1373 — CB-1285 regression test asserts literal workflow text instead of a parsed gate check
- **Severity:** `P3`
- **Location:** `xtask/src/ci.rs:543-549` (test module), `xtask/tests/xtask_suite/release_gates.rs` (`install_sh_src.matches("function escape_exec(").count() == 1`)
- **Evidence:** The test `include_str!`s `windows-paths.yml` and asserts the substrings `"branches: [main]"` and `"types: [opened, synchronize, reopened, ready_for_review]"`; the install-script test counts a literal function header (pitfall #15).
- **Trigger / Impact:** Equivalent YAML (block-style lists, reordered types) fails CI, while a removed filter whose text survives in a comment still passes.
- **Suggested Fix:** Move the PR draft/branch-scoping rule into the `cargo xtask workflows` gate as a parsed check over all PR-triggered workflows.

#### Area: egui UI (`ui-egui`, `ui-nav`, `ui-kit`)

##### Pass 4 — Simplification, maintainability, and test quality

### CB-1374 — Dead `ToggleDiag` / `CycleContingencyCi` intents and constant diagnostics/CI-method draft state left after R34.1 removed their controls
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/intents/mod.rs:33,42,98,104` (`ContingencyCiTarget`, `DiagToggleFlag`, `StatParamsIntent::{CycleContingencyCi, ToggleDiag}`), `crates/ui-egui/src/egui_shell/intents/stat_params.rs:448,489` (`cycle_contingency_ci`, `toggle_diag_flag`), `crates/ui-egui/src/dialogs_canvas/edit_params/commit_intents.rs:165-182` (`unsupported_contingency_ci_error`)
- **Evidence:** `4718f062` deleted the only production senders of `ToggleDiag` (the ANOVA/two-group diagnostics check-lists) and `CycleContingencyCi` (the contingency segmented row); the only remaining sender is a test (`crates/ui-egui/tests/ui_shell_suite/welcome_and_nav.rs:1152`). `cycle_contingency_ci` now re-assigns the default method strings, so `unsupported_contingency_ci_error` can never return an error, yet it is still consulted from several modal predicates and commit paths. The commit also added `#[allow(dead_code)]` on unused `with_definition` builders (`choices.rs:63,112,161`).
- **Trigger / Impact:** No user-visible effect; roughly a hundred lines of unreachable intent, handler, and state remain, plus an error path that cannot fire (anti-bloat rule 7).
- **Suggested Fix:** Delete both intent variants, enums, handlers, the `contingency_*_ci_method` fields, and `unsupported_contingency_ci_error`; render the fixed method names as constants; remove the unused builders or their `allow` attributes.

### CB-1375 — Hardcoded English strings replace previously localized diagnostics labels
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal/options_diagnostics.rs:57-75` (`render_tab_residuals`), `crates/ui-egui/src/egui_shell/stats_modals/stat_params_tabs.rs:172` (`render_stat_diagnostics_tab`), `crates/ui-egui/src/egui_shell/stats_modals/contingency.rs:149`, `crates/ui-egui/src/egui_shell/stats_modals/analyze_picker.rs:152`
- **Evidence:** The ANOVA Diagnostics tab previously labelled its controls with `tr(rc.locale, "stat_params.label.qq_diagnostics")` and `"stat_params.label.residuals_table"`; the R34.1 replacement uses English literals ("Residual plots, Q-Q normality checks, … generated automatically on ResultSheet tabs.", "Homogeneity of variances (Brown–Forsythe / Bartlett) — computed automatically"). Further literals: the two-group diagnostics note, "Read-only indicator: computed automatically by the engine for 2×2 tables.", and (from `21c19724`) the Analyze picker's "Search box is empty" disabled reason.
- **Trigger / Impact:** In every non-English locale these tabs, chips, and tooltips show English; the ANOVA tab regressed from localized text (same class as CB-1321).
- **Suggested Fix:** Add catalog keys in `crates/i18n/locales/catalog.tsv` and look them up with `tr(locale, …)`.

### CB-1376 — Bottom-banner height measurement duplicates the render-time summary text builder
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:376-414` (`bottom_banner_summary_text`, `measure_bottom_banner_height_pt`) vs `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:416-512` (`render_bottom_banner`)
- **Evidence:** `21c19724` added `bottom_banner_summary_text`, a line-for-line copy of the summary arms of `render_bottom_banner`'s `match kind`; `render_center_stage` sizes `banner_rect` from the copy while the (now wrapping) label renders the original.
- **Trigger / Impact:** Editing one copy's wording or adding a banner kind without the other makes the banner reserve the wrong height, clipping its second line or leaving blank space.
- **Suggested Fix:** In `render_bottom_banner`, take the summary from `bottom_banner_summary_text(app, kind)` and keep only the per-kind "why" text and widget-ID prefix in the render match.

### CB-1377 — New adversarial and sanity GUI sweeps contain assertions that cannot fail
- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/ui_shell_suite/adversarial_sweeps.rs:620-654` (`adversarial_downstream_graph_result_and_column_delete`), `crates/ui-egui/tests/ui_shell_suite/adversarial_sweeps.rs:474-545` (`adversarial_keyboard_focus_trap_and_shortcut_leak`), `crates/ui-egui/tests/ui_shell_suite/gui_sanity_sweeps.rs:1372-1450` (`vision_qa_capture_pack`)
- **Evidence:** (a) The first block deletes the publication layout's first graph with `cascade: false` and asserts only `if non_cascade.is_ok()`; the example embeds that graph in a layout, so `has_live_dependents` always rejects the delete and the dangling-reference, render, and undo checks never run (the cascade case named in the doc comment is never exercised). (b) For the Find/Replace modal the Escape check reads `active_dialog != ActiveDialog::None`, but Find/Replace is tracked by `app_modals.find_replace_open` and never sets `active_dialog`; the shortcut-leak checks are skipped silently when no textbox is found (`if let Some(tb)`, pitfall #7). (c) `vision_qa_capture_pack` renders twelve full-window screenshots and asserts only a non-empty PNG with non-zero size.
- **Trigger / Impact:** CI stays green if non-cascade deletion leaves dangling layout references or Escape stops closing Find/Replace; the capture pack spends suite time without testing behaviour ("Earn every test").
- **Suggested Fix:** (a) Assert the `Conflict` error, then run the integrity checks after `cascade: true`; (b) check `find_replace_open` for that modal and return `Err` when no textbox is found; (c) make the capture pack opt-in QA tooling or give it real pixel/contrast assertions.
