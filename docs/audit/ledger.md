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
- **Finding IDs:** Sequential starting at `CB-1378` (`CB-001`–`CB-1377` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md)). Zero gaps or duplicates.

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

### Audit wave `c58b00b4..70a9bb6d` (Passes 1–4)

_Line numbers in this wave refer to `70a9bb6d`. Scope: every line added or changed in `c58b00b4..70a9bb6d` that was not moved verbatim (`425758a8` widget consolidation), in three review areas (egui UI / ui-kit / i18n; chart, doc model, and figure-style features; mutation-test waves, xtask gates, and distilled pitfall docs). All 12 commits were reviewed in all four passes; 30 findings (CB-1378–CB-1407): 0 `P0`, 2 `P1`, 7 `P2`, 21 `P3`. Every finding was re-checked against `770073d4` (current `main`); one finding that #588 fixed there (the fit-equation auto-scroll memo) was dropped._

#### Area: XY error-bar policy, i18n draft languages, vision QA fixes, widget consolidation, mutation-test waves, xtask self-expiry (`9d43cb6e`, `5063da0b`, `989eeec7`, `425758a8`, `4aecf0ad`, `06aa5b97`, `047a3812`)

##### Pass 1 — Bugs and unintended behaviour

### CB-1378 — Default XY graphs at `n <= 3` hide all variability: the CI bar is suppressed but the replicates are never drawn
- **Severity:** `P1`
- **Location:** `crates/chart-core/src/xy/mod.rs:345-379` (`should_omit_default_xy_small_n_error_bar`, `summarize_xy_subcells`), `crates/chart-core/src/xy/series.rs:1058` (`XyMarkerCtx::use_replicates`), `crates/doc/src/graph/spec.rs:639-641`
- **Evidence:** New XY series default to `y_error_bars: Some(ErrorBarSpec::default())`. For raw replicates with `n <= 3` the new predicate collapses the bounds to `(center, center)`, so no bar is drawn, but markers still use `use_replicates: !data.replicates.is_empty() && spec.y_error_bars.is_none()`, which is `false`, so only the mean marker is drawn. Unlike the column-graph predicate (which fires only when a replicate overlay exists), the XY predicate has no such guard. F4.1/SP2.2 require points with a central mark and no error bar; the new tests only check that error-bar strokes vanish.
- **Trigger / Impact:** Any new `UnifiedV1` XY graph of duplicate or triplicate data — the common dose-response layout — shows bare means with no points, no bars, and (because the error-bar group is elided) no dispersion subtitle. Rows with mixed `n` silently show a CI on some points and nothing on others. Before `9d43cb6e` the CI was drawn.
- **Suggested Fix:** When the default bar is omitted, draw that row's individual replicates with a mean mark (decide `use_replicates` per omitted row/series), and add a test asserting `n` replicate markers at `n = 3`.

### CB-1379 — "Draft languages" toggle closes the whole menu when the Language list is flattened into the overflow menu
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:836-862` (`render_locale_variant_items`), flattened path `:928-934`, overflow `ui.menu_button` at `:241`
- **Evidence:** The non-flattened Language submenu is built as a `SubMenuButton` with `PopupCloseBehavior::CloseOnClickOutside` so the toggle can expand in place. When the View menu moves into the overflow "»" menu, the same plain `egui_button` toggle renders inside a `ui.menu_button` section that keeps egui's default close-on-click behaviour.
- **Trigger / Impact:** In a narrow window, clicking "Draft languages ▸" in the overflow menu closes the menu; the draft locales appear only after reopening it.
- **Suggested Fix:** Give the overflow section a `CloseOnClickOutside` menu config (or render the toggle as a `SubMenuButton`) and close explicitly on locale selection, as the non-flattened path does.

### CB-1380 — Menu "Draft languages" disclosure exposes a glyph-decorated name and no expanded state to AccessKit
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:836-838` (`render_locale_variant_items`)
- **Evidence:** `let toggle_caption = format!("    {draft_lbl} {}", if draft_expanded { "▾" } else { "▸" });` becomes the accessible name, and no `set_expanded` is emitted, unlike the shell's other disclosures, which keep the name clean and report state through `set_expanded`. Only the inspection metadata gets the clean label.
- **Trigger / Impact:** Screen-reader users hear the padding and arrow glyph and cannot tell whether the list is expanded; `ui_inspect` and AccessKit disagree.
- **Suggested Fix:** Set the AccessKit label to `draft_lbl` and `set_expanded(draft_expanded)` on the toggle response (or reuse the shared disclosure helper).

##### Pass 4 — Simplification, maintainability, and test quality

### CB-1381 — `dispersion_subtitle_bottom_y` re-derives the subtitle baseline in a second copy that already diverges from the emitter
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/dispersion.rs:160-177` (`dispersion_subtitle_bottom_y`) vs `crates/chart-core/src/scales/dispersion.rs:186-234` (`emit_dispersion_subtitle`); caller `crates/chart-core/src/column_grouped/brackets_cld.rs:757-758`
- **Evidence:** The helper added by `989eeec7` copies the emitter's baseline formula but uses `14.0_f64.max(font_size_pt + 2.0)` where the emitter clamps against the plot top, omits the emitter's `scene_has_emitted_error_bars` check, and ignores its shrink-to-fit font size.
- **Trigger / Impact:** Brackets are pushed below a subtitle band that is not drawn when small-*n* or missing-`N` rules drop the error-bar caption, and any change to the emitter's placement silently reopens the bracket/subtitle overlap this commit fixed.
- **Suggested Fix:** Factor one `dispersion_subtitle_layout(...) -> Option<(caption, font_pt, baseline_y)>` used by both the emitter and the bracket ceiling.

### CB-1382 — Mirror test: the Cauchy weighted-residual test recomputes its expectation with the production formula
- **Severity:** `P3`
- **Location:** `crates/fit/src/solver/irls_tests.rs:129-170` (`finalize_cauchy_weighted_residuals_recomputes_cauchy_weights_and_handles_non_finite`) vs `crates/fit/src/solver/irls.rs:425-449`
- **Evidence:** The expected values use the same `w_y_scale`, call the production `compute_rsdr(&abs_res, k_free).max(1e-12 * w_y_scale)`, and apply the same `(y - yh) * sqrt_w / sqrt(1 + z^2)` weighting (pitfall #8). The non-finite branch's comment says the residuals are not overwritten, but nothing asserts it.
- **Trigger / Impact:** A wrong scale or weighting formula passes because expected and actual share the derivation; the test kills mutants without validating the residuals.
- **Suggested Fix:** Pin expectations from an independent reference (e.g., R `MASS::rlm` with Cauchy psi, or a hand-derived table) and assert the non-finite branch leaves `weighted_res` unchanged.

### CB-1383 — Builtin gradient sweep pins hard-coded model counts
- **Severity:** `P3`
- **Location:** `crates/fit/tests/core_suite/builtin_grad_and_derived.rs:171` and the adjacent count assertions
- **Evidence:** The test asserts `analytic_grad_models.len() == 119` (and two further counts of 70), so adding or retiring any built-in model fails the test without indicating a defect (pitfall #2/#15 class).
- **Trigger / Impact:** Every legitimate equation-library change breaks CI and invites rubber-stamp count edits.
- **Suggested Fix:** Assert the property per model (every analytic gradient matches finite differences) and derive totals from the catalog instead of literals.

### CB-1384 — New `0o000`-permission platform tests fail when run as root
- **Severity:** `P3`
- **Location:** `crates/platform/src/private_fs/tests.rs:371-379` (`verify_unix_dir_checked_isolates_mode_masks_and_single_fault_guards`), `crates/platform/src/private_fs/tests.rs:432-437` (`read_private_secret_file_unix_isolates_single_fault_guards`)
- **Evidence:** The tests `chmod 0o000` a parent directory and expect `PermissionDenied`; as root the inspection succeeds, so `locked_res.unwrap_err()` panics and the secret-file read returns `Ok(None)`. The repository's root guard (`xtask/src/layers/lint_policy.rs:720`, `return; // running as root ignores 0o000 permissions`) is not applied, and the temp directory leaks on failure.
- **Trigger / Impact:** The platform suite fails in root containers (common in CI images and dev containers) for reasons unrelated to the code under test.
- **Suggested Fix:** Probe readability after `chmod 0o000` and return early when running as root, as `lint_policy.rs` does, and use a drop guard to restore permissions.

### CB-1385 — Mutation-kill waves add more wiring-only tests
- **Severity:** `P3`
- **Location:** `crates/fit/src/result/` (`is_withheld_in_predicted_y_irls` test), `crates/fit/src/filters_tests.rs` (`uses_t_axis`), `crates/fit-models/src/dsl/model_tests.rs` (`budget.exceeded = true; assert!(budget.is_exceeded())`), `crates/fit-models/src/dsl/vm.rs` (`unreachable_is_defined`)
- **Evidence:** Each test sets a field or flag and asserts the trivial getter returns it, which "Earn every test" (AGENTS.md) rules out.
- **Trigger / Impact:** Suite time and maintenance with no defect-detection value.
- **Suggested Fix:** Delete them or cover the behaviour through a real code path (e.g., a fit whose budget is actually exhausted).

### CB-1386 — R35.5 self-expiry leaves the whole-file design-token lists unchecked, which already hold stale entries
- **Severity:** `P3`
- **Location:** `xtask/src/design_tokens/mod.rs:14-15` (`POPUP_PRIMITIVE_FILES`, `EXEMPT_FILES`; also `CHART_EXEMPT_FILES`), `docs/ROADMAP.md:418-426`
- **Evidence:** `047a3812` made per-span exemptions self-expiring, but the scanner `continue`s on `EXEMPT_FILES` before collecting exemptions and never checks the whole-file lists for staleness. `EXEMPT_FILES` names `crates/ui-egui/src/egui_shell/driver.rs`, which no longer exists, and `POPUP_PRIMITIVE_FILES` names `crates/ui-egui/src/egui_shell/widgets.rs`, which contains no `Area::new`. R35.5 is still `Owner: open · Status: todo` in the roadmap although it landed.
- **Trigger / Impact:** Stale whole-file exemptions accumulate unnoticed (and would silently re-exempt a new file at a reused path), defeating the self-expiry goal; roadmap status is inaccurate.
- **Suggested Fix:** Fail the gate when a whole-file list entry does not exist or no longer needs the exemption, drop the two stale entries, and mark R35.5 done.

#### Area: distilled pitfall docs (`dcff415a`)

##### Pass 4 — Simplification and maintainability

### CB-1387 — Distilled pitfall rules link to source files that the crate extractions moved
- **Severity:** `P3`
- **Location:** `docs/pitfalls.md:24,56,60,88,128` (rules #3, #11, #12, #19, #29)
- **Evidence:** At `70a9bb6d` these links resolve to nothing: `crates/fit/src/dsl/special.rs` (now `crates/fit-models/src/dsl/special.rs`), `crates/format/src/archive/io.rs` (now `crates/format-core/src/archive/io.rs`), `crates/platform/src/private_fs.rs` (now `crates/platform/src/private_fs/mod.rs`), `crates/stats/src/power.rs` (now `crates/stats-power/src/power/mod.rs`), and `crates/ui-egui/src/control_io/transport.rs` (now `transport/mod.rs`). Rule #3 still names `crates/ui-egui/locales/catalog.tsv`, which moved to `crates/i18n/locales/catalog.tsv` (the same stale path appears in `docs/ROADMAP.md:68,231`). `dcff415a` rewrote these rules after the extractions but did not re-point the links.
- **Trigger / Impact:** Contributors following the always-loaded pitfall rules land on missing files and may conclude the guarded code no longer exists; the catalog rule points regeneration at a dead path.
- **Suggested Fix:** Re-point the links, and consider having an existing docs gate check that repository-relative links in `docs/pitfalls*.md` resolve.

#### Area: sheet colour tags, diverging colour maps, layout gutters, ResultSheet freezing, Apply Style From (`08a040cd`, `ddcfa585`)

##### Pass 1 — Bugs and unintended behaviour

### CB-1388 — Monte Carlo simulation silently reuses a frozen result's snapshot in every iteration
- **Severity:** `P1`
- **Location:** `crates/monte-carlo/src/chain.rs:210-225` (`assemble_scratch_doc`), `crates/engine/src/dag/recalc.rs:604-622` (frozen block), `crates/monte-carlo/src/lib.rs:283-300`
- **Evidence:** `assemble_scratch_doc` copies every chain result sheet with `rs.clone()`, so `frozen: true` survives into the scratch document. After each simulated source is injected, recompute reaches `if existing.frozen { … return Ok(RecomputeOutcome::SkippedFrozen) }` and leaves the stored outputs untouched; the loop only checks for `Failed` and then reads the tracked scalars from the unchanged snapshot. Nothing in `curvebook-monte-carlo` checks `frozen`.
- **Trigger / Impact:** Freeze a *t*-test result, then run a Monte Carlo power simulation on its source table that tracks that result's *P* value: every iteration returns the observed *P*, so power is reported as 0 % or 100 % with a zero-width interval and no warning — a wrong scientific result.
- **Suggested Fix:** Clear `frozen` on the copied chain sheets in `assemble_scratch_doc` (the scratch document is discarded), and add a test with a frozen chain member.

### CB-1389 — Apply Style From copies data-dependent tick label formats (`Antilog`, `AbsoluteDecimal`, `Categorical`) onto the target axes
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph/style.rs:46-52` (`copy_axis_style`: `target.tick_format = donor.tick_format`), called at `:288-292` for X, Y and Y2
- **Evidence:** `TickLabelFormat::Antilog` prints a linear tick `x` as `10^x`, `AbsoluteDecimal` drops the sign, and `Categorical(..)` replaces numbers with table titles (`crates/chart-core/src/scales/ticks.rs:1145-1158`). These describe how the donor's data are encoded (pre-logged X, population pyramid, category axis), not visual style, yet the Frame & Axes group (on by default) copies them (pitfall #18).
- **Trigger / Impact:** Applying style from a dose-response graph with log-concentration X and Antilog labels to a graph with X in µM 0–100 relabels the tick "20" as "1e20"; a pyramid donor makes negative fold-changes print as positive. Axis numbers on publication figures become wrong.
- **Suggested Fix:** Do not copy `tick_format`, or copy only between purely numeric display styles (Decimal, PowerOfTen, ScientificE, EngineeringSi) when the axis scales match.

### CB-1390 — Frozen flag is copied into cloned, pipeline-applied and template result sheets, which then never compute
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs:594-625` (`remap_result_sheet`), `crates/engine/src/cmd/sheet/apply_pipeline.rs:367`, `crates/format-core/src/archive/mod.rs:593-606` (template strip)
- **Evidence:** `remap_result_sheet` copies the whole `ResultSheet`, including `frozen`, and with `clear_results` only clears outputs and sets `Dirty`; the data-sheet clone path resets `frozen`, the result path does not. The template strip likewise sets `Dirty` and clears outputs but keeps `frozen`. A frozen `Dirty` sheet is excluded from the dirty closure and recompute returns `SkippedFrozen`.
- **Trigger / Impact:** Freeze a result, then apply its analysis pipeline to another table or start a project from a `.cbtemplate` containing it: the new results are frozen, empty and never compute. `sheet.cloneFamily` without `clear_results` shows the donor's statistics next to the clone's different data.
- **Suggested Fix:** Reset `frozen` (and normalise status) in `remap_result_sheet` and the template strip, or make keeping it an explicit opt-in as for data sheets.

### CB-1391 — `table.convertArchetype` wipes a frozen ResultSheet's snapshot and rewrites its spec
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:299-303` (`finalize_broken_dependents`), `:208` (`remap_result_and_graph_dependents`), `crates/engine/src/cmd/table/convert/impact.rs:41-50`
- **Evidence:** The conversion path's only frozen check (`ensure_no_frozen_downstream_link_matching`) covers data sheets. A frozen result whose remap fails is passed to `dag::clear_failed_result_sheet`, which clears its outputs and marks it `Failed` while `frozen` stays `true`; remappable frozen results have their specs rewritten in place. `sheet.delete`, `sheet.rename` and `analysis.*` refuse frozen results; conversion does not.
- **Trigger / Impact:** Freeze a result of a Column table, then convert the table (with `allow_lossy`) to a kind its spec cannot be remapped to: the preserved snapshot is erased, recoverable only by undo.
- **Suggested Fix:** Refuse the conversion with `SheetFrozen` when a frozen result would break, or skip frozen results in remap/finalize and mark them `FrozenStale`.

### CB-1392 — Chart data resolution and template hooks treat `FrozenStale` results as missing, so the graph goes blank
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/lib.rs:293` (`resolve_data_sheet`; callers in `xy/series.rs` and `column_grouped/mod.rs`), `crates/chart-core/src/scales/template_hooks.rs:43,69`, `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/shared.rs:97`
- **Evidence:** `08a040cd` added `is_computed_readable()` (true for `UpToDate` and `FrozenStale`) and switched `lookup_scalar`, the upstream resolver, histogram and transform code to it, but `resolve_data_sheet` and `template_hooks` still filter on `is_computed_up_to_date()`; the unresolved-source warning then reports the sheet as "not found".
- **Trigger / Impact:** A graph plots a transform/normalize result; freeze it and edit the source table. The result keeps its outputs, but the graph renders empty with "primary data sheet … not found", `{result:…}` title hooks go blank, and the estimation plot drops its bootstrap — defeating the purpose of freezing.
- **Suggested Fix:** Use `is_computed_readable()` in these resolvers and add an explicit `FrozenStale` case to the warning.

### CB-1393 — Methods report reverts to spec intent for `FrozenStale` snapshots (pitfall #10)
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe.rs`, `describe_regression.rs`, `describe_groups/two_group.rs`, `describe_groups/anova.rs`, `describe_models.rs` (all `is_computed_up_to_date()` gates on runtime metadata)
- **Evidence:** Every read of executed-method metadata is gated on `is_computed_up_to_date()`, which is false for `FrozenStale`, although the sheet still displays its computed outputs and `observation_accounting()` / `runtime_p_value_method()` already use `is_computed_readable()`. The report falls back to spec text for the binning fallback, the predicted-Y IRLS withheld-criteria note, Yuen trim counts, and bootstrap B/seed.
- **Trigger / Impact:** Freeze a frequency distribution that used the single-bin fallback, then edit the data: the methods report now names Sturges binning while the displayed snapshot used the fallback.
- **Suggested Fix:** Gate these reads on `is_computed_readable()` through one shared helper.

### CB-1394 — Diverging centring on a `Symlog10` colour scale is done in linear space, so the reference value is not at the neutral colour
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/scales/colorbar.rs:69-76` (`apply_diverging_center_domain`, `Linear | Symlog10` branch)
- **Evidence:** The domain is made symmetric in data space (`c ± half_width`), but colours are normalised in transformed space, and symlog is symmetric only about 0; the `Log10` branch correctly centres in log space. `ColorChannelMapping::center` documents the reference at the 0.5 midpoint.
- **Trigger / Impact:** DivergingBlueRed, `Symlog10 { linthresh: 1 }`, centre 10, data 0–20: `t(10) ≈ 0.79`, so values from about 3.6 to 10 — below the reference — are drawn in the "above" hue.
- **Suggested Fix:** For `Symlog10`, compute the half-width in transformed space and map back with the symlog inverse, as the `Log10` branch does.

### CB-1395 — Error-bar style copied by Apply Style From is later treated as a target override and skipped
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph/style.rs:56-62` (`error_bar_has_style_override`) and its callers; `crates/chart-core/src/figure_style.rs:405-412` (`resolve_error_bar_stroke_pt`)
- **Evidence:** `ddcfa585` copies the donor's error-bar dash, stroke and cap only when the target's bar equals the target defaults. The first apply writes the donor's values into the target series; the next apply classifies them as an override, skips them and reports "kept N target override(s)", and the renderer prefers the stored value over the copied role. Before this commit the copy was unconditional.
- **Trigger / Impact:** Apply style from donor A (1.5 pt dashed bars), then from house-style donor B: the target keeps A's bars unless the user knows to tick "reset target overrides".
- **Suggested Fix:** Carry the donor's bar style through the graph-level roles (`error_bar_pt`, `error_cap_width_pt`) instead of series values, or record the value's provenance.

##### Pass 2 — Hardening and robustness

### CB-1396 — Freezing a `Failed` or `Dirty` result later promotes it to a readable `FrozenStale` and hides the failure
- **Severity:** `P3`
- **Location:** `crates/engine/src/dag/recalc.rs:604-622`, `crates/engine/src/cmd/sheet/order_extract.rs:107-121` (`sheet.freeze`)
- **Evidence:** `sheet.freeze` accepts any status, and the frozen block sets `FrozenStale` on any upstream edit regardless of the prior status. `FrozenStale` passes `is_computed_readable` and the upstream status check, so the failure code and message are lost.
- **Trigger / Impact:** An analysis fails, the user freezes it and edits the source: the sheet now presents as a frozen snapshot with no outputs, the Failed banner disappears, and downstream hook errors become "scalar not found".
- **Suggested Fix:** Transition only `UpToDate → FrozenStale`, or refuse to freeze computed sheets that are not `UpToDate`.

##### Pass 3 — Performance

### CB-1397 — Apply Style From modal clones and restyles the whole target `GraphSpec` on every frame
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/dialogs_canvas/graph_overlays.rs:785-791` (`preview_applied_spec`), called from `crates/ui-egui/src/egui_shell/graph_modals/apply_style.rs:238`
- **Evidence:** Each repaint runs `target.spec.clone()` (series, annotations, point overrides) and `apply_style_from_with_reset` (pitfall #20). The preview also uses only `target_graph_id` when several targets are selected.
- **Suggested Fix:** Cache the preview keyed on donor, target, copy groups, reset flag and document revision.

##### Pass 4 — Simplification and maintainability

### CB-1398 — Apply Style From copies a diverging ramp without its `center`
- **Severity:** `P3`
- **Location:** `crates/doc/src/graph/style.rs:405-427` (`donor_continuous` tuple omits `center`)
- **Evidence:** Ramp, bins, clip colours and NaN colour are copied; the target keeps its own `center`, so a sequential target (`center: None`) receiving a diverging ramp uses min/max mapping.
- **Trigger / Impact:** A DivergingBlueRed donor centred at 0 applied to a Viridis target puts the neutral colour at the data midpoint, not at 0.
- **Suggested Fix:** Copy `center` with a diverging ramp (or default it to `Some(0.0)`), and clear it with a non-diverging ramp.

### CB-1399 — Figure-style cascade treats built-in default values as "unset", so explicit series values equal to the default are overridden
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/figure_style.rs` (`resolve_error_bar_stroke_pt` 1.0, `resolve_error_cap_width_pt` 4.0, `resolve_marker_style` 5.0/1.0/`default_marker_shape(idx)`, `resolve_xy_fit_curve_pt`), `crates/chart-core/src/column_grouped/brackets_cld.rs:479-484,1101-1105`
- **Evidence:** With a graph role `marker_diameter_pt = 7`, a series explicitly set to 5.0 renders at 7 while the inspector shows 5. The shape cycle compares against the palette slot in the renderer but the position index in the doc-side reset and override count (`style.rs:465,516-525`).
- **Suggested Fix:** Store per-series overrides as `Option` (None = inherit) with a migration, and use one index consistently.

### CB-1400 — Two persisted grid-gutter fields reconciled through a default-value sentinel
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/protrusions.rs:623-625`; `crates/doc/src/layout.rs:391-396` vs `crates/doc/src/layout_grid.rs:156-159`
- **Evidence:** `col_gap_pt = if (pg.col_gap_pt - default_gap).abs() > 1e-9 { pg.col_gap_pt } else { layout.spec.col_gutter_pt }` — an explicit protrusion-grid gap equal to `DEFAULT_LAYOUT_GUTTER_PT` (12 pt) is indistinguishable from "unset", and the same quantity now has two persisted sources of truth that the UI writes both of.
- **Trigger / Impact:** A layout with an explicit 12 pt protrusion-grid gap and a 4 pt layout gutter renders 4 pt gaps.
- **Suggested Fix:** Make the protrusion-grid gaps `Option<f64>` (None = inherit) or migrate them into the layout gutters.

#### Area: hover tooltips, tooltip migration, AccessKit and localization sweep (`de780d2d`, `70a9bb6d`)

##### Pass 1 — Bugs and unintended behaviour

### CB-1401 — Popover focus-opener records are not cleared on most close paths, so a stale opener later receives focus
- **Severity:** `P3`
- **Location:** `crates/ui-kit/src/widgets/focus_shortcuts.rs:95-110` (`capture_popover_opener`), `crates/ui-kit/src/widgets/action_menu.rs:716,801-805`, `crates/ui-egui/src/egui_shell/status_footer/popovers.rs:56-62,129-135,372-382`
- **Evidence:** `capture_popover_opener` returns early when a record already exists. The record is removed only on Escape/click-outside (`restore_popover_opener`) or item pick (`clear_popover_opener`); re-clicking the trigger (inside the anchor), `close_all_footer_popovers`, and the branch that closes the stats popover when `active_stats` becomes `None` leave it behind.
- **Trigger / Impact:** Open the footer stats popover from a focused inspector field, close it by clicking the summary again, later reopen it from elsewhere and press Escape: focus jumps back to the old field. Dropdowns sharing one popup ID across triggers behave the same way.
- **Suggested Fix:** Drop the record whenever the popover is not shown in a frame (e.g., stamp it with the frame number), or clear it on every programmatic close.

### CB-1402 — Modal-opener fallback uses a "last focused widget" that is never cleared, so dismissing a modal can refocus a field the user already left
- **Severity:** `P3`
- **Location:** `crates/ui-kit/src/widgets/focus_shortcuts.rs:23-50` (`record_non_modal_focus`, `capture_modal_opener_focus`); caller `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:312-322`
- **Evidence:** `record_non_modal_focus` writes the last focused ID only when something is focused and never clears it; `capture_modal_opener_focus` falls back to it (`ctx.memory(|m| m.focused())…or(fallback)`) and dismissal calls `request_focus` on it. `SavedModalOpener::modal_id` is stored but never read, so a nested sub-modal's dismissal consumes the single global record while its parent is still open.
- **Trigger / Impact:** Type in an inspector text field, click the empty canvas (focus drops), open Preferences by shortcut and press Escape: focus returns to the text field and subsequent single-key shortcuts type into it.
- **Suggested Fix:** Clear the fallback when no widget is focused in a non-modal frame (or remove the fallback), and key the record by `modal_id` or remove the unused field.

### CB-1403 — Closing an in-window menu by clicking elsewhere returns keyboard focus to the menu button
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:300-307` (`prev_menu_opener` restore)
- **Evidence:** Whenever last frame had an opener and no menu is open now, the code calls `request_focus(prev_opener)`, guarded only by `enabled && intents.is_empty() && !is_text_edit_focused`. It does not distinguish Escape (restore expected) from a pointer click on another surface; grid focus lives in app state, not egui focus, so nothing contests it.
- **Trigger / Impact:** Open File, then click a grid cell or the canvas to dismiss it: egui focus returns to the File button, so a following Enter/Space re-activates the menu instead of acting on the clicked surface.
- **Suggested Fix:** Restore focus only when the menu closed by keyboard (record the dismissal kind, or skip when a pointer press landed outside the menu bar).

##### Pass 4 — Simplification, maintainability, and test quality

### CB-1404 — The same "label/button with modal tooltip" helper is copied into four modal families
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/helpers.rs:110-125`, `crates/ui-egui/src/egui_shell/graph_modals/helpers.rs:76-103`, `crates/ui-egui/src/egui_shell/import_wizard/mod.rs:648-666`, `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula.rs:316`
- **Evidence:** Both `modal_label_with_tooltip` copies are identical (hover-sensed label, trailing-colon trim, `ModalAlwaysOpen` tooltip); `app_button_with_tooltip` and `record_button_with_tooltip` match line for line; the import-wizard variants differ only in taking a catalog key. `FormCtx::section_title_with_tooltip` already chooses the mode from `z_layer`.
- **Trigger / Impact:** Per-dialog boilerplate (rule 7); tooltip-mode fixes must be repeated in four places.
- **Suggested Fix:** Add `FormCtx::label_with_tooltip` / `strong_label_with_tooltip` and one button wrapper, and delete the per-family copies.

### CB-1405 — Studio tooltip helpers duplicate `ui_kit`'s resolver, double each API as `*_with_reason`, and keep a dead tooltip branch
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/helpers/layout.rs:27-47` (`studio_resolved_tooltip`), `:423-480` (`studio_two_col_row`, `studio_two_col_row_inner`), `:658-694` (`studio_switch_patch_row`); `crates/ui-egui/src/egui_shell/trailing_studio/helpers/dropdowns.rs` (`*_with_reason` twins)
- **Evidence:** `studio_resolved_tooltip` re-implements `ui_kit::tooltips::resolve_structured_tooltip` and already differs (it drops the summary when a control is disabled without a reason). `studio_two_col_row_inner`'s new `tooltip` arm is dead: its only caller (`layout.rs:430`) passes `None`. Seven helpers gained `*_with_reason` twins, and the `studio.disabled.modal_dialog_active` fallback expression is repeated across the studio.
- **Trigger / Impact:** Parallel wrappers (rule 7) whose two tooltip resolvers have already drifted.
- **Suggested Fix:** Give the base helpers an optional `disabled_reason`, delete the twins, add one `effective_disabled_reason` helper, call `ui_kit::show_domain_help_tooltip` directly, and remove or wire the dead `tooltip` parameter.

### CB-1406 — New R31.10 tooltips pair hard-coded English titles with localized bodies
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/source.rs:42,119,317,419,479`, `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/steps.rs:153,190,382,630`, `crates/ui-egui/src/egui_shell/import_wizard/convert_modal.rs:52`, `crates/ui-egui/src/egui_shell/app_modals/checkpoints.rs:54,88,101`
- **Evidence:** `de780d2d` rewrote these lines to pass English literals ("Column Start", "Create Checkpoint", "Delimiter:", …) as tooltip titles or labels while the body comes from `tr(locale, "tooltip.…")`; some are new titles on disabled-reason cards. The `70a9bb6d` localization sweep did not cover the import wizard or checkpoints.
- **Trigger / Impact:** In non-English locales these controls show an English label and a tooltip that starts in English and continues in the user's language (the hard-coded-English class distilled into the localization rules).
- **Suggested Fix:** Add catalog keys for these labels and titles and route them through `tr(locale, …)`.

### CB-1407 — New focus/hygiene UI test asserts literal catalog text
- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/ui_shell_suite/chrome_motion_scroll.rs:804-805` (`modal_escape_restores_opener_focus_and_hygiene_invariants_hold`)
- **Evidence:** `assert_eq!(fit_tip, "Fit canvas to viewport"); assert_eq!(curvebook_ui_egui::tr("zh-CN", "inspector.cvd.normal"), "正常");` compare catalog strings with literals rather than behaviour (pitfall #15).
- **Trigger / Impact:** Any wording or translator edit to either key breaks the UI suite without naming what to update.
- **Suggested Fix:** Delete the two literal assertions; if a "no command IDs in tooltip text" check is wanted, add it to the catalog `xtask` gate.

### Audit wave `70a9bb6d..770073d4` (Passes 1–4)

_Line numbers in this wave refer to `770073d4`. Scope: every non-moved line added or changed in `70a9bb6d..770073d4` (chiefly the #588 remediation commit `b1afc5be`, plus `594f3acd`, `770073d4`, and the `harfrust`/`vello_cpu` bumps), including a check of each wave-1 finding (`CB-1335`–`CB-1377`) that #588 marks as remediated; an incomplete fix is recorded as a new finding. Findings are appended here as each area is verified._
