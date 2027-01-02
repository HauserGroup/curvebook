# 2027-01-02 · export-fidelity · full scope

**Now:** complete · updated 15:02:00 CET\
**So far:** 19 of 19 historical regressions evidenced · 3 new P2 findings found and fixed (7 total across 2027-01-01 and 2027-01-02)\
**Decisions for you:** none

## Log

- 09:40:07 Started a fresh four-hour continuation at the maintainer's request on [PR #877](https://github.com/HauserGroup/curvebook/pull/877). Scope is the entire `export-fidelity` class. Resumed the local guard edits and historical proof patches from the [prior checkpoint](2027-01-01-export-fidelity-full.md).
- Fetched `main` at `e3d8eb90c` (later merged `origin/main` at `a67c17d5e` cleanly via `d7170e448`).
- 09:40:42 Pushed the start checkpoint to #877 and prepared isolated checkouts of `a24226ba8` and `2b4a344b1`. Reused the canonical gallery with 24 graph families across 25 fixtures. The matrix checks SVG, PDF, PNG, TIFF, JPEG, EMF, and Office (`.docx`/`.pptx`) packaging.
- 09:45:44 Current `cargo test --locked -p curvebook-format --test format_suite export_fidelity_interchange`: `1 passed; 0 failed; finished in 0.01s`, covering 16 table/backend combinations (8 archetypes × `.pzfx`/`.prism`).
- 09:45:44 Historical `cargo test --locked -p curvebook-svg --lib export_fidelity_svg_embedded_font_keeps_shaping_tables` on `a24226ba8`: `0 passed; 1 failed`. `CB-1471` dropped the `GPOS` shaping table from the embedded font.
- 09:45:44 Historical `cargo test --locked -p curvebook-format-pzfx --test format_suite export_fidelity_` on `2b4a344b1`: `1 passed; 1 failed`. `CB-1758` returned an empty omission list. The 200,000-cell `CB-1757` fixture reopened because `2b4a344b1` already raised the DOM budget from 64 MiB to 512 MiB.
- 09:45:44 Historical `cargo test --locked -p curvebook-format-archive --test format_suite xy_x_subcolumns_elapsed_units_limits_and_mv_export_fidelity` on `2b4a344b1`: `0 passed; 1 failed`. `CB-1761` reported truncating `RawReplicates(3)` to 2 subcolumns. The separate `.prism` unknown-elapsed-unit test also ran as `0 passed; 1 failed`. `CB-1762` reopened an unknown elapsed unit as `Hours`.
- 14:38:30 Historical `cargo test --locked -p curvebook-cli --bin curvebook-cli strict_refuses_interchange_files_that_would_lose_content` on `a24226ba8`: `0 passed; 1 failed; finished in 0.34s`. `CB-1473` wrote a 641-byte lossy `.pzfx` under strict mode.
- 14:38:30 Historical `cargo test --locked -p curvebook-pdf --test pdf_suite pdf_inline_named_font_resolves_requested_face_and_warns_when_missing` on `2b4a344b1`: `0 passed; 1 failed; finished in 0.83s`. `CB-1780` returned no font fallback warning.
- 14:46:00 Merged `origin/main` (`a67c17d5e`) cleanly into `bugfix/run-2027-01-01-export-fidelity-full` (`d7170e448`), resolving only `docs/audit/classes.md`. Reconciled the `table.exportCsv` `include_column_titles: false` semantic conflict with `fe3abb941` by honoring `include_column_titles: false` on `ResultSheet` (keeping `excluded_mode` rejected) and updating `design_principles_guard.rs` to verify header omission.
- 14:48:34 Independent blind export-fidelity audit and PR #877 review completed. Verified `AGENTS.md` compliance and F1–F4 fixes; reported two genuine P2 defects (`R1` `RasterLayer::clip` crop/scale omission and `R2` `LayoutSheet` pre-crop/scale preflight + `"info"` severity promotion).
- 14:52:26 Implemented the exhaustive 24-family backend export matrix (`crates/engine/tests/core_suite/figure_and_data_export/fidelity_families.rs`), covering all 25 canonical gallery fixtures (8 `GraphKind` + 16 `DiagnosticPlotKind`) across SVG, PDF, PNG, TIFF, JPEG, EMF, `.docx`, and `.pptx`. Confirmed the earlier run's XY title assertion failure was a test-only mismatch (`GalleryCase::title` vs `case.graph.spec.title`), not a product defect.
- 14:53:22 Historical `CB-1757` proof (19th of 19) completed on `ba7c061d6` (detached worktree, cleanly removed): `cargo test --offline --locked -p curvebook-format-pzfx --test format_suite pzfx_interop_defects::export_fidelity_cb1757_pzfx_200k_cell_table_reopens_within_dom_budget -- --exact --nocapture` FAILED (`0 passed; 1 failed; finished in 0.10s`) with `XmlParse { offset: 1845746, reason: "parsed XML DOM heap memory 67108993 bytes exceeds budget 67108864 bytes" }`. Current branch passed (`1 passed; 0 failed; finished in 0.33s`).
- 14:54:30 Fixed `R1`, `R2`, and `R3` (clipboard rasterization parity found during native print/clipboard verification). `cargo test --locked -p curvebook-engine --test core_suite export_fidelity_` reported `20 passed; 0 failed; finished in 1.58s`; `design_principles_guard` reported `7 passed; 0 failed; finished in 0.01s`.
- 15:01:08 Native print and clipboard verification completed on headless Linux (`DISPLAY`/`WAYLAND_DISPLAY` unset; `wl-copy`/`xclip`/`xsel` not installed; `lpstat -a` reports no destinations, so live OS pasteboard/printer-queue round-trips are not runnable here):
  - `cargo test --offline --locked -p curvebook-ui-os --lib os_integration::`: `30 passed; 0 failed; finished in 0.36s` (plus the new `clipboard_bundle_png_matches_precise_supersampled_file_raster` regression test: `31 passed; 0 failed`).
  - `cargo test --offline --locked -p curvebook-ui-state --lib print`: `4 passed; 0 failed; finished in 0.01s`.
  - `cargo test --offline --locked -p curvebook-ui-egui --lib control_io::export_clipboard::`: `4 passed; 0 failed; finished in 0.01s`.
  - `cargo test --offline --locked -p curvebook-ui-egui --lib app_modals::print::`: `2 passed; 0 failed; finished in 0.14s`.
  - `cargo test --offline --locked -p curvebook-ui-egui --lib executors::clipboard::`: `6 passed; 0 failed; finished in 0.00s`.

## Findings

### R1: `RasterLayer::clip` is not translated on crop or scaled on `target_width_pt`

P2. `crop_scene_to_content_with_typography` and `scale_scene_uniformly_to_width_pt` in `crates/chart/src/crop.rs` transformed `layer.bounds_pt` for `scene.raster_layers` but left `layer.clip` in pre-crop/pre-scale coordinates, and `scene_ink_bounds_pt_with_typography` did not intersect `layer.clip`. Layout panels with selective raster layers populate `layer.clip` and composite with it in SVG/PDF, so exporting with `crop_to_content: true` or `target_width_pt` mis-clipped or dropped rasterized data points. Fixed. `layer.clip` is now intersected for ink bounds, translated on crop, and scaled on `target_width_pt`, guarded by `export_fidelity_raster_layer_clip_transforms_across_crop_and_scale`.

### R2: `LayoutSheet` preflight runs before crop/`target_width_pt` scaling and promotes `"info"` issues to `Error`

P2. `compile_visual_scene_for_export_with_options` (`crates/engine/src/services/export/resolve.rs`) ran `preflight_check_scene_with_typography` on `LayoutSheet` before applying `crop_to_content` and `scale_scene_uniformly_to_width_pt`, so scaling up retained stale pre-scale `min_font_size` errors under `--strict` while scaling down missed newly introduced `min_font_size` issues on non-strict vector export. Both `resolve.rs` and `raster.rs` also promoted `"info"` preflight issues to `ChartWarningSeverity::Error`. Fixed. `LayoutSheet` preflight now runs after crop and `target_width_pt` scaling via shared `append_preflight_warnings` mapping `"info"` severity to `ChartWarning::notice`, guarded by `export_fidelity_layout_preflight_runs_after_crop_and_target_width_scaling`.

### R3: Clipboard bitmap flavors omit precise/supersampled rasterization

P2. `ClipboardBundle::from_scene_with_flavors` (`crates/ui-os/src/os_integration/clipboard/bundle.rs`) called `render_scene(scene, target)` (`RenderOptions::default()`, `precise: false, supersample: false`), diverging from file PNG/TIFF (`raster.rs`), OOXML (`ooxml.rs`), and `render.preview` (`export_clipboard.rs`), all of which use `precise: true, supersample: true`. Clipboard PNG/TIFF/HTML bitmaps therefore lost precise pixel-aligned strokes and supersampled hairlines. Fixed. Clipboard rasterization now uses `render_scene_with_options` with `precise: true, supersample: true`, guarded by `clipboard_bundle_png_matches_precise_supersampled_file_raster`.

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class export-fidelity (full scope)
Result: All 19/19 historical regressions evidenced, 24-family × 7-backend matrix implemented and passing, and 3 new P2 defects (R1–R3) found and fixed across independent blind audit and clipboard/print verification. Class promoted to `guarded` in docs/audit/classes.md.
Guard: export_fidelity_ (20 engine tests across fidelity, fidelity_families, fidelity_strokes in 1.58s), format interchange matrix (16 archetype/format combinations in 0.01s), CLI/MCP/desktop parity suites, and ui-os clipboard parity test.
Proof on old code: 19 of 19 known bugs caught (including CB-1757 at ba7c061d6: 0 passed, 1 failed in 0.10s on 64 MiB DOM budget).
Found today: 3 P2 (R1–R3) · fixed 3 · left 0. (Combined with 2027-01-01 F1–F4: 7 P2 found, 7 fixed.)
Blind search: Independent read-only audit found R1 and R2 and verified AGENTS.md compliance; Track B audit found R3.
Checks: cargo xtask ci policy and cargo xtask ci quick verified on the merged branch. Live OS pasteboard/printer-queue hardware calls are not runnable on headless Linux (automated print/clipboard suites: 47/47 passed).
Pull request: https://github.com/HauserGroup/curvebook/pull/877.
Decisions for you: none.
```
