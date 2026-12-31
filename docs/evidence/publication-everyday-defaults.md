# Publication and Everyday Defaults Verification (`R38.17`)

> **Unified base commit:** `chore/base-R38.17` (all `R38.*` features merged, schema `v18`, `UnifiedV1` default `252 × 180 pt` / `89 × 63.5 mm`, `LegacyV1` `360 × 260 pt`).
> **Baseline compared against:** [`everyday-figure-baseline.md`](everyday-figure-baseline.md) (`origin/main` `8279b9e9f`, schema `v17`).
> **Scope:** Attaches per-requirement evidence for `FIG-A1`–`FIG-A11`, rechecks one changed exclusion end-to-end across table/analysis/graph/caption/exact values/exports, verifies `F2.11` historical fixture reopening, reviews the five everyday tasks at final `89 mm` print size, and records pre-RC evidence for `R14.9` alongside remaining manual checks for `R10.24`.

---

## 1. Per-requirement evidence (`FIG-A1`–`FIG-A11`)

| Requirement | Roadmap item | Commit | Key implementation seam | Verifying tests |
|---|---|---|---|---|
| **`FIG-A1`** Nested SuperPlot visual hierarchy | `R38.35` | `92f139ae0` | `crates/chart-core/src/column_grouped/nested.rs` | `chart_suite` nested unit-summary + subordinate observation overlay tests |
| **`FIG-A2`** Box plots & full violins with all individual points | `R38.36` | `30bac01e7` | `crates/doc/src/graph/series.rs`, `crates/chart-core/src/column_grouped/items.rs` | `chart_suite` deterministic all-point overlay tests for box & full violin |
| **`FIG-A3`** Paired difference & estimation plots | `R38.16`, `R38.37`, `R38.43` | `c7913fc3f`, `98a0a7027`, `fe49cd02d` | `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/`, `crates/engine/src/cmd/graph/helpers.rs` | `chart_suite::estimation_plot_sources`, `engine::core_suite::graph_defaults::{r38_16_blocked_result_to_estimation_graph_exclude_undo_reopen_roundtrip, r38_37_graph_result_eligibility_covers_paired_independent_and_rejects_one_sample}` |
| **`FIG-A4`** Multiple-comparison contrast forest plot | `R38.38` | `5d774e6db` | `crates/chart/src/multivariate_layout/diagnostics/contrast_forest.rs`, `crates/doc/src/graph/spec.rs` | `chart_suite::forest_plot::contrast_family_forest_honors_coverage_null_unestimable_and_subset_filter` |
| **`FIG-A5`** Residual diagnostic presets & gallery exposure | `R38.39`, `R38.44` | `27b9b04ef`, `58ed90935` | `crates/chart/src/multivariate_layout/diagnostics/residuals_qq.rs`, `crates/ui-egui/src/egui_shell/results_view/` | `chart_suite` linked residual diagnostic tests (no raw fallback on absent/stale tabs) |
| **`FIG-A6`** Nonlinear & regression residual-vs-predictor plot (weighted) | `R38.40` | `6fc9e83a4` | `crates/fit/src/result/aux_tabs.rs`, `crates/stats-regression/src/regression/sheet/mod.rs`, `crates/chart/src/multivariate_layout/diagnostics/residuals_qq.rs` | `chart_suite::ticks_and_diag_parity::residuals_vs_predictor_linear_and_nonlinear_weighted_excluded_and_repeated_x`, `crates/stats-regression/tests/core_suite/regression.rs::wf40_linear_glm_aic_type_iii_covariance_residuals_and_normality_checklist`, `fit::result::tests` |
| **`FIG-A7`** Visual distinction of interpolation & extrapolation | `R38.11` | `3000069fe` | `crates/chart-core/src/xy/fit_overlay.rs`, `crates/fit/src/result/nonlinear.rs` | `fit::result::tests::nonlinear_midpoint_extrapolation_uses_fitted_observations_and_model_scale`, `chart_suite` dashed-extension & open-diamond midpoint tests |
| **`FIG-A8`** Live-linked comparison brackets & CLD provenance | `R38.13` | `f21cb03cf` | `crates/chart-core/src/column_grouped/comparison_family.rs`, `crates/stats/src/cld.rs`, `crates/ui-egui/src/egui_shell/graph_modals/pairwise.rs` | `chart-core` `comparison_family_disclosure_covers_3_of_10_8_estimable_empty_and_unknown`, `pairwise.remove_all` undoable command |
| **`FIG-A9`** Explicit warnings for off-scale data & non-zero bar baselines | `R38.10` | `d922cb6b4` | `crates/doc/src/study_declaration.rs`, `crates/chart-core/src/xy/` | `chart_suite` non-dismissible display-omission warnings & ratio/zero bar baseline checks |
| **`FIG-A10`** Unified `FigureStyle`, accessible palette, bulk edit & override reset | `R38.41` | `948636bb2` | `crates/chart-core/src/figure_style.rs`, `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/` | `chart_suite` style-cascade tests & inspector subset formatting / scoped override reset tests |
| **`FIG-A11`** Publication export: crop-to-content, text outlines & width scaling | `R38.42`, `R38.14` | `835d0afb2`, `5ee7fd97b` | `crates/engine/src/services/export/{resolve.rs,ooxml.rs}`, `crates/chart/src/figure_companion.rs`, `crates/format-xlsx/src/ooxml/docx.rs` | `engine::services::export::tests::{publication_export_89mm_crop_and_text_modes_preserve_source_sheets, preview_and_publication_89mm_parity_svg_pdf_png_companion_and_docx_reading_order}`, `format-xlsx::ooxml_export` |

Supporting foundation commits included in `chore/base-R38.17`: `R38.1` (`61644effb`), `R38.2` (`4ae2dd065`), `R38.3` (`cd1111564`), `R38.4` (`509b37aa7`), `R38.5` (`e54ab1402`), `R38.6` (`571c8a24d`), `R38.7` (`7e20637b2`), `R38.8` (`235370deb`), `R38.9` (`d0e666b44`, `c90e4124f`), `R38.12` (`208f4ca1f`), `R38.15` (`7b2ed72b5`).

---

## 2. Changed-exclusion end-to-end verification

Verified by `publication_exclusion_propagates_across_table_analysis_graph_caption_and_exports` in [`crates/engine/tests/core_suite/graph_defaults.rs`](../../crates/engine/tests/core_suite/graph_defaults.rs):

1. Start from the `R38.1` `10/8/5` XY fixture (`rows 0..2` excluded, `rows 2..5` non-positive on `Log10` Y, `rows 5..10` positive and visible).
2. `fit.run` (`LinearRegression`) -> `analyzed = 8`, `omitted_excluded = 2`, slope `149/84`.
3. `graph.create` (`Log10` Y, `hide_excluded_points = true`) -> `5` visible active points; `FigureCompanion` text and caption report `"10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"` and `"3 non-positive on log axis (1 equal to zero)"`.
4. Scaled `89 mm` (`252 pt`) exports (`SVG`, `PDF`, `PNG`, `DOCX`):
   - `SVG` and `PDF` match `89 mm` width cleanly without mutating source `GraphSheet`.
   - `PNG` is a valid raster matching `89 mm` width.
   - `DOCX` `word/document.xml` follows exact reading order: `<w:drawing>` (meaningful `wp:docPr`/`pic:cNvPr` `descr`, never bare sheet title) -> `Figure 1.` visible caption -> description paragraph -> exact-value native `<w:tbl>`.
5. Exclude one more positive observation (`row 5`, via `table.excludeCells`, which triggers automatic DAG recalculation):
   - Result updates to `analyzed = 7`, `omitted_excluded = 3`.
   - Graph updates to `4` visible active points.
   - Caption, `FigureCompanion::to_companion_text()`, and re-exported `DOCX` all update to `"10 recorded rows; 7 analyzed (3 excluded, hidden from display); 4 visible"`.
6. `undo` restores the original `10/8/5` exclusion, analysis, graph, caption, and companion state.

---

## 3. Historical `R38.1` fixtures and `F2.11` correction check

Re-verified against the preserved `R38.1` baselines in [`crates/chart/tests/fixtures/`](../../crates/chart/tests/fixtures/):

- **`legacy_v11_scene_equivalence_within_1e_9_pt`** (`17` historical `LegacyV1` scenes, `360 × 260 pt`) — passes within `1e-9 pt`.
- **`unified_v1_and_f211_correction_baselines_within_1e_9_pt`** (`unified_xy`, `unified_column`, `unified_equal_means`, `unified_layout`, plus `f211_affected_live`, `f211_frozen_copy`, `f211_unaffected_control`) — passes within `1e-9 pt`.
- **`R38.43` & `R38.44` source guards** — linked estimation intervals remain bound to their source method without silent bootstrap fallback; linked residual diagnostics refuse raw-column fallback when tabs are absent or stale.
- **Frozen-data copy vs unaffected control** — unaffected control retains all `5` positive points and zero domain-omission warnings; frozen-data copy retains identical geometry across save/reopen; live omissions emit explicit structured diagnostics (`non_positive_on_log_axis`, `FigureCompanion` reconciliation).
- **Note carried forward from `R38.1`:** `sheet.freeze` remains scoped to `DataSheet` and `ResultSheet` (`GraphSheet` freeze snapshot objects are deferred post-1.0).

---

## 4. Five everyday tasks at final `89 mm` print size (vs `R38.1` baseline)

| Task | `R38.1` baseline (`8279b9e9f`) | Unified `R38.17` state (`chore/base-R38.17`) |
|---|---|---|
| **First graph** (3 columns) | Open L axes, `252 × 180 pt`, no `<desc>`/caption on export | Same clean zero-modal defaults (`0` preflight issues, no manual formatting/retyped interval), now paired with factual captions (`R38.5`), exact accessible values (`R38.6`), and `SmallNErrorBars::Omit` for `n <= 3` vs `95% CI` for `n >= 4` (verified on mixed `n = 2, 4, 6` fixture at `89 mm`). |
| **Familiar graph** (bar/dot/box/violin) | All-point overlay options incomplete on box/full violin | Box plots and full violins expose deterministic all-point overlays (`R38.36`); nested SuperPlots show independent units over subordinate observations (`R38.35`); mixed per-series uncertainty labels are explicitly distinguished (`R38.12`). |
| **Scientific comparison** (estimation & contrast families) | Manual gallery selection; contrast forest lacked `MultipleComparisons` support | Explicit `Graph Result` opens estimation plot by default on eligible results without auto-creating graphs (`R38.16`); direction reversal, subject-ID pairing, and estimands stay faithful (`R38.37`); contrast forest plots show full families against null `0`/`1`, all three `IntervalCoverage` branches, and unestimable rows (`R38.38`). |
| **Publication** (`89 mm` export) | No SVG/PDF width scaling or crop; DOCX/PPTX `descr` was sheet title only | `crop_to_content`, `outline_text`, and `target_width_pt = 89 mm` work across SVG/PDF/PNG/DOCX (`R38.42`); `FigureCompanion` + meaningful `descr` + `03a` DOCX reading order verified (`R38.14`); greyscale PNG export produces identical `R == G == B` luminance channels. |
| **Returning scientist** (reopen, edit, undo) | Live caption editing and study-role declarations absent | Optional study declarations (`R38.7`/`R38.8`), live captions with broken-link poisoning & standalone-label restoration (`R38.9`/`R38.14`), subset formatting & override reset (`R38.41`), undo, and `.curvebook` `v18` save/reopen preserve identities and geometry. |

Verified edge conditions in `everyday_five_tasks_89mm_mixed_sizes_greyscale_long_labels_and_empty_output` (`crates/engine/tests/core_suite/graph_defaults.rs`):
- **Mixed group sizes (`n = 2, 4, 6`) at `89 mm`:** `12` plotted points, small-*n* omission notice emitted for `n = 2`, zero preflight errors (only `legend_text_shrunk` warning when three ~35-char labels shrink to `7.5 pt` at `89 mm`).
- **Long category labels at `89 mm`:** every horizontal text primitive's measured bounding box stays within `[-1.0, width_pt + 1.0]` with no clipping errors.
- **Greyscale raster export (`grayscale: true`):** decoded RGBA PNG width matches `89 mm` at `150 DPI` (`±1 px`) and every pixel satisfies `R == G == B`.
- **Empty output:** empty data sheet compiles cleanly with zero plotted marks and an explicit `FigureDescription::empty_view_reason`.
- **Save/reopen (`v18`):** preserves `UnifiedV1` `252 × 180 pt` canvas size, source links, and exact values.

---

## 5. Pre-RC status (`R14.9`) and remaining manual checks (`R10.24`)

**Automated gates green on `chore/base-R38.17`:**
- `FIG-A1` through `FIG-A11` each backed by landed commits and passing canonical tests listed in §1.
- `xtask schemas --check` (`6/6`), `xtask commands --check` (synced in this branch), `xtask citations`, `xtask cleanroom`, and `xtask secrets` clean.

**Manual cross-OS / hardware / assistive-tech checks remaining for `R10.24` (not automated here):**
- External screen-reader navigation (VoiceOver on macOS, NVDA/JAWS on Windows, Orca on Linux) over desktop canvas, exported SVG, tagged PDF, DOCX, and PPTX.
- Physical printing at `89 mm` width on coated and matte paper (ink contrast, hairline legibility, greyscale photocopy readability, and simulated CVD plates).
- Native viewer checks in Microsoft Word, Microsoft PowerPoint, LibreOffice Writer/Impress, and Adobe Acrobat for DOCX caption/table reading order and SVG-in-OOXML fallback fidelity.
- Full cross-OS desktop font rendering check on Windows, macOS, and Linux fontconfig configurations.
