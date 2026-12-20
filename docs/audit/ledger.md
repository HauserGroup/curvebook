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
- **Finding IDs:** Sequential starting at `CB-1335` (`CB-001`–`CB-1334` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md)). Zero gaps or duplicates.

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
