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

_Audit wave `v0.1.0-beta.5..6d4cb7fa` (Passes 1–2): 24 verified findings (`CB-1252`–`CB-1275`; 0 `P0`, 5 `P1`, 10 `P2`, 9 `P3`)._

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
