# 2027-01-01 · design-principles

**Now:** step 6 of 6, complete · updated 20:27 CET · deadline 21:39 CET
**So far:** guard proven (10/10 initial guard tests failed for expected reasons on `origin/main` `aff264d12`; expanded to 11/11 passing after Step 5) · 15 found (3 P1, 11 P2, 1 P3), 15 fixed · PR [#875](https://github.com/HauserGroup/curvebook/pull/875)
**Decisions for you:** 1. Expose new `v0.5.0..HEAD` export options (`crop_to_content`, `crop_margin_pt`, `target_width_pt`) on CLI `convert`/`export`/batch and MCP `export_file` (plus `excluded_mode`/`include_column_titles` on MCP `export_file`)? 2. Migrate hardcoded English strings in new `v0.5.0..HEAD` UI panels (`study_design_panel`, `caption_section`, `subset_overrides`, `mv_formula_catalog`, `mv_formula_confirm`, `results_interpret`, `export_figure_pub_controls`, `confidence_control`) into `catalog.tsv` across all locales in a follow-up? 3. Update `docs/file-formats.md` Schema v18/v19 notes to enumerate all `v0.5.0..HEAD` persisted fields alongside `study_design`/`TemplateMetadata`?

## Log
- 19:40 Started. Deadline 21:39 CET (2 h). Class: `design-principles` ("DO THE CODE CHANGES ADHERE TO OUR DESIGN PRINCIPLES OR ARE THERE DEVIATIONS?"). Scope: surfaces, commands, schemas, and UI added or changed in `v0.5.0..HEAD` (pre-v0.5.0 surfaces intentionally left out; class marked `partial` in `classes.md`). `origin/main` is `aff264d12`, CI green (`53180457810`). Open run PRs: 1 (`#873`, below limit of 3).
- 19:43 Audited 7 new/changed `v0.5.0..HEAD` UI files and 6 Engine/CLI/MCP/Schema areas against `DP1`–`DP7`, `I1`–`I9`, `SP1`–`SP8`, `VP1`–`VP8`, `AGENTS.md`, and `docs/pitfalls.md`.
- 19:54 Engine guard (`design_principles_guard.rs`, 7 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 7 failed in 0.18s, catching F1–F8 cleanly.
- 19:55 UI guard (`design_principles_ui_guard.rs`, 3 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 3 failed in 0.07s, catching F9–F11 cleanly.
- 19:56 Pushed branch `bugfix/run-2027-01-01-design-principles` and opened draft PR [#875](https://github.com/HauserGroup/curvebook/pull/875).
- 20:03 Fixed F1–F11 across `curvebook-doc`, `curvebook-engine`, and `curvebook-ui-egui`. All 10 guard tests passed (7 engine in 0.01s, 3 UI in 0.20s).
- 20:05 Regenerated and verified `docs/schemas/document.schema.json` (`xtask schemas --check`, 6 files) and `docs/commands.md` (`xtask commands --check`, 155 commands).
- 20:06 Regression suites green: `curvebook-doc` (143 passed), `curvebook-engine --lib` (232 passed), `same_everywhere_guard` (12 passed). Committed and pushed (`f3735d4ce`).
- 20:07 Launched fresh Step 5 Independent Fix Reviewer and Blind Searcher subagents.
- 20:12 Blind Searcher reported 4 real gaps (`F12`–`F15`): `table.randomizeGroups` `GroupSpecInput` missing `deny_unknown_fields`, `table.simulateXy` overwrite / `table.importCsv` replace dropping `study_design`, simultaneous Primary buttons in MV Trailing Studio (`study_design_panel.rs`), and missing modal `disabled_reason` / disabled hover tooltips in `study_design_panel.rs`.
- 20:15 Reviewer reported 5 issues in `f3735d4ce`: wrong index space in `table.setTitles` caption rename, missed sibling `export_delimited_artifact` on `ResultSheet`, `FigureCaptionSpec` schema marking `skip_serializing_if` `spans` as required, overly strict `status_codes` conflict check blocking valid mixed text+numeric survival codes, and negative-only assertion in the German locale hint test.
- 20:16 Applied all 5 Reviewer fixes + all 4 Blind Searcher fixes (`F12`–`F15`), regenerated `docs/schemas/document.schema.json`, and verified all 11 guard tests pass (7 engine in 0.01s, 4 UI in 0.08s).
- 20:20 Ran `cargo fmt --all` and `cargo xtask ci quick --base origin/main`: all 12 policy gates passed (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`); `xtask workflows` halted because `actionlint`/`shellcheck` are not installed locally (offline YAML check passed).
- 20:26 Fixed 1 `clippy::type_complexity` warning in `titles.rs`; `cargo clippy --locked -p curvebook-doc -p curvebook-engine -p curvebook-ui-egui --all-targets -- -D warnings` passed with 0 warnings, and all 7 test suites passed (`curvebook-doc`: 143, `curvebook-engine --lib`: 232, `dp_guard_`: 7, `same_everywhere_guard`: 12, `dp_ui_guard_`: 4, `inspector_alignment`: 6, `stats_modals_option_effectivity`: 7).
- 20:27 Updated `docs/audit/classes.md` (`design-principles` marked `partial`), finalized run file and PR [#875](https://github.com/HauserGroup/curvebook/pull/875), and removed `/tmp/cb-run-2027-01-01-design-principles`.

## Findings

### F1: `table.convertArchetype` silently drops `DataSheet.study_design`
- **Severity:** `P1` (data loss / `Pitfall #18`, `#35`)
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:171-178`
- **Smallest case:** Set `study_design` on a `Column` sheet via `table.setStudyDesign`, then run `table.convertArchetype` to `MultipleVariables`; `study_design` became `None`.
- **State:** fixed (preserves and remaps `study_design` through `impact.col_plan`, poisoning unmappable columns to `StudySourceRef::Broken`).

### F2: `sheet.delete` leaves dangling `StudySourceRef::Sheet` bindings unpoisoned
- **Severity:** `P2` (`Pitfall #35`)
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs:1006-1013`, `crates/doc/src/study_design.rs`
- **Smallest case:** Bind `reference_group` and `normalization_basis` to `StudySourceRef::Sheet { sheet_id: "ref-1", col: Some(0) }`, then delete `ref-1`; both stayed `Sheet` instead of becoming `StudySourceRef::Broken`.
- **State:** fixed (added `StudyDeclaration::poison_deleted_sheet_ids` and wired it into `sheet.delete`).

### F3: `table.exportCsv` and `export_delimited_artifact` silently ignore `excluded_mode` and `include_column_titles: false` on `ResultSheet`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/cmd/table/cells/export_csv.rs:99-113`, `crates/engine/src/services/export/tabular.rs:124-138`
- **Smallest case:** Call `table.exportCsv` on a `ResultSheet` with `excluded_mode: "blank"` or `include_column_titles: false`; command succeeded and echoed the ignored fields in the reply JSON.
- **State:** fixed (rejects explicit `excluded_mode` and `include_column_titles: false` on `ResultSheet` targets with `BadInput` and JSON pointers in both `table.exportCsv` and shared `export_delimited_artifact`).

### F4: Figure and DOCX exports silently ignore inapplicable `crop_margin_pt` / `crop_to_content`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/services/export/resolve.rs:392-395`, `crates/engine/src/cmd/export.rs:962-968`
- **Smallest case:** Call any of the 10 figure export commands (`export.{jpg,pdf,png,svg,tiff}`, `graph.export{Emf,Pdf,Png,Svg}`, `layout.exportEmf`) with `crop_margin_pt: 6.0` and `crop_to_content` omitted/`false`, or call `export.docx` with `figure_sheet_ids: []` and `crop_to_content: true` / `crop_margin_pt: 4.0`.
- **State:** fixed (shared rejection in `resolve.rs` for all 10 figure export commands, plus empty-figures rejection in `exec_export_docx`).

### F5: Unknown nested keys and contradictory survival status params accepted silently
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/doc/src/study_design.rs`, `crates/doc/src/analysis/biostats_anova.rs:924`, `crates/engine/src/cmd/analysis/key_gates.rs:106-125`
- **Smallest case:** Pass an unknown key inside `study_design.allocation` / `normalization_basis` to `table.setStudyDesign`, or inside `status_codes` (or conflicting `status_codes.event` + `event_code`) to `analysis.run` (`cox_ph`/`kaplan_meier`).
- **State:** fixed (added `#[serde(deny_unknown_fields)]` on `StudyDeclaration`, `StudySourceRef`, `StudyNormalizationBasis`, `SurvivalStatusCodes`, and rejected per-slot conflicts between `status_codes.{event,censored}` and `event_code`/`censored_code` in `key_gates.rs` while preserving valid mixed text+numeric pairs).

### F6: `graph.editCaption` ignores inapplicable params per `action` and pushes undo on no-op calls
- **Severity:** `P2` (`Pitfall #37`, `#28`)
- **Location:** `crates/engine/src/cmd/graph/caption.rs:547-740`
- **Smallest case:** Call `graph.editCaption` with `action: "reset", text: "unused"` (accepted silently), or call `action: "sync"` / `action: "reset"` twice (incremented undo depth and reported `mutated: true`).
- **State:** fixed (added per-action parameter validation with JSON pointers, and returned `CommandOutcome::read_only` when `desired_caption == snapshot.spec.caption`).

### F7: `CaptionBindingTarget::Group` falsely poisoned on column rename / unmapped on auto-plot column insert
- **Severity:** `P2` (`Pitfall #18`, `#35`)
- **Location:** `crates/doc/src/graph/caption.rs`, `crates/engine/src/cmd/table/titles.rs:891-903`, `crates/engine/src/cmd/table/structure.rs:272-279`
- **Smallest case:** Initialize live caption on a 2-column graph, insert a column at index 0, rename shifted col 1 (`table.setTitles`), then sync caption; `group_count:0` was falsely poisoned to `CaptionBindingTarget::Broken`.
- **State:** fixed (added `FigureCaptionSpec::rename_group_label` resolving plotted series index in `table.setTitles`, and `FigureCaptionSpec::map_group_columns` for auto-plot graphs in `table.insertColumn`).

### F8: Untyped/unconstrained `v0.5.0..HEAD` JSON schemas (`GraphSpec.caption`, `ResultSheet` fit/support records, `table.setStudyDesign`)
- **Severity:** `P3` (`AGENTS.md` §3.5, `Pitfall #3`)
- **Location:** `crates/doc/src/graph/caption.rs`, `crates/doc/src/schema/document.rs`, `crates/engine/src/cmd/table/study_design.rs`, `docs/schemas/document.schema.json`
- **Smallest case:** Inspect `project_document_schema()` and `cmd::registry().get("table.setStudyDesign")`; `GraphSpec.caption` was bare `{"type":["object","null"]}`, `fit_precision_classes`/`fitted_curve_support`/`extrapolated_midpoints` set `additionalProperties: true` with signed `data_set_index`, and `table.setStudyDesign` erased `study_design` to opaque `Value`.
- **State:** fixed (added typed `FigureCaptionSpec` schema with `required: []` matching `skip_serializing_if`, closed `additionalProperties: false` and `minimum: 0` on `data_set_index`, wired typed `study_declaration_param_schema` with inlined `SheetId`, and regenerated `docs/schemas/document.schema.json`).

### F9: `check_formula_overwrite_target` omits `ds.frozen` check
- **Severity:** `P1` (frozen-sheet write guard bypass / `Pitfall #34`, `#13`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula_confirm.rs:47-50`
- **Smallest case:** Call `check_formula_overwrite_target` on a frozen `MultipleVariables` sheet with entered data; returned `Some(FormulaOverwriteConfirmState)` instead of `None`.
- **State:** fixed (returns `None` when `ds.frozen`).

### F10: Raw unregistered `small_button("Dismiss")` in `results_interpret.rs` and missing `disabled_reason` in `caption_section.rs`
- **Severity:** `P2` (`Pitfall #16`, `I5.9`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/results_interpret.rs:646-662`, `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/caption_section.rs:334-350,438-455`
- **Smallest case:** Open a legacy result with `producer_revision: None` while a modal is active; `inspector.results.provenance_dismiss.0` was absent from `FrameInspectMeta` and the raw `small_button` remained clickable.
- **State:** fixed (replaced raw `small_button` with `ui_kit::egui_button` gated by `ctx_in.enabled`, registered in `FrameInspectMeta` with localized `disabled_reason` + hover tooltip; added `disabled_reason` + hover tooltip to both `caption_section.rs` prose textboxes).

### F11: `ConfidenceLevelControl` hardcodes dot-decimal hint `"0.01–99.99"` in comma-decimal locales
- **Severity:** `P2` (`Pitfall #17`, `localization.md`)
- **Location:** `crates/ui-egui/src/egui_shell/ui_kit/confidence_control.rs:90-97`
- **Smallest case:** Open `Edit Parameters` → `Options` under German locale (`de`) and clear `edit.conf.input`; rendered hint showed `"0.01–99.99"` instead of `"0,01–99,99"`.
- **State:** fixed (formats hint using `spec.decimal_separator`).

### F12: `table.randomizeGroups` silently ignores unknown nested keys in `GroupSpecInput::Weighted`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/cmd/table/simulate.rs:473-485`
- **Smallest case:** Call `table.randomizeGroups` with `groups: [{ "label": "Control", "weight": 1, "unknown_key": 42 }, "Treated"]`; succeeded silently.
- **State:** fixed (added `#[serde(deny_unknown_fields)]` on `GroupSpecInput`).

### F13: `table.simulateXy` overwrite and `table.importCsv` replace silently drop `DataSheet.study_design`
- **Severity:** `P1` (data loss / `Pitfall #18`, `#35`)
- **Location:** `crates/engine/src/cmd/table/simulate.rs:334-340`, `crates/engine/src/cmd/table/import/csv.rs:357-362,496-501`
- **Smallest case:** Set `study_design` on an XY sheet, then overwrite via `table.importCsv` (`replace: true`) or `table.simulateXy`; `study_design` became `None`.
- **State:** fixed (preserves and remaps `study_design`, poisoning out-of-range columns to `StudySourceRef::Broken`).

### F14: Two simultaneous Primary action buttons in MV Trailing Studio (`I4.1`)
- **Severity:** `P2` (`I4.1`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/study_design_panel.rs:330`
- **Smallest case:** Select a `MultipleVariables` sheet on the Formula sub-tab and expand `Study Design`; both `inspector.mv.apply_formula` and `inspector.study_design.apply` rendered with `ButtonRole::Primary`.
- **State:** fixed (removed `.with_primary(true)` from optional `inspector.study_design.apply`).

### F15: Missing modal `disabled_reason` and disabled hover tooltips in `study_design_panel.rs` (`I5.9`)
- **Severity:** `P2` (`I5.9`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/study_design_panel.rs:182-184,268-299`
- **Smallest case:** Expand `Study Design` on an unfrozen sheet while a modal is active; all 5 role dropdowns and 2 textboxes had `enabled: false, disabled_reason: None` and no disabled tooltips.
- **State:** fixed (uses `effective_disabled_reason` and attaches `TooltipSpec::with_disabled_reason` on both textboxes).

## Final report

```text
IMPROVEMENT RUN 2027-01-01 · class design-principles (partial, v0.5.0..HEAD)
Started / deadline / ended: 19:39 CET / 21:39 CET / 20:27 CET
Result: Guarded and fixed 15 design-principle deviations (3 P1, 11 P2, 1 P3) across v0.5.0..HEAD commands, schemas, and UI panels, plus 5 Reviewer hardenings; marked class `partial` in `docs/audit/classes.md` because pre-v0.5.0 surfaces were intentionally left out.
Guard: `crates/engine/tests/core_suite/design_principles_guard.rs` (7 tests) + `crates/ui-egui/tests/ui_shell_suite/design_principles_ui_guard.rs` (4 tests) · 11 tests / ~60+ generated cases per run · 0.09 seconds
Proof on old code: 10 of 10 initial guard tests failed for the exact expected reasons on `origin/main` (`aff264d12`) before fixes (7 engine in 0.18s catching F1–F8; 3 UI in 0.07s catching F9–F11); missed: 4 additional gaps (F12–F15) later caught by Blind Searcher and closed in Step 5
Found today: 15 (3 P1: F1, F9, F13; 11 P2: F2–F7, F10–F12, F14–F15; 1 P3: F8) · fixed 15 · left 0
Blind search: Found 4 real gaps (F12 `table.randomizeGroups` nested unknown keys, F13 `table.simulateXy`/`table.importCsv` replace dropping `study_design`, F14 duplicate Primary button in MV studio, F15 missing modal `disabled_reason`/tooltips in `study_design_panel.rs`) — all 4 fixed and guarded
Checks: `cargo xtask ci quick --base origin/main` passed all 12 policy gates (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`); `xtask workflows` offline YAML passed (`actionlint`/`shellcheck` not installed locally). `cargo clippy --locked -p curvebook-doc -p curvebook-engine -p curvebook-ui-egui --all-targets -- -D warnings` passed (0 warnings). Tests passed: `curvebook-doc` (143), `curvebook-engine --lib` (232), `dp_guard_` (7), `same_everywhere_guard` (12), `dp_ui_guard_` (4), `inspector_alignment` (6), `stats_modals_option_effectivity` (7). Not run: full workspace integration test matrix (covered by hosted CI on PR #875).
Pull request: https://github.com/HauserGroup/curvebook/pull/875 (draft)
Decisions for you: 1. Expose new v0.5.0..HEAD export options (`crop_to_content`, `crop_margin_pt`, `target_width_pt`) on CLI `convert`/`export`/batch and MCP `export_file`, plus `excluded_mode`/`include_column_titles` on MCP `export_file`? 2. Migrate hardcoded English strings in new v0.5.0..HEAD UI panels (`study_design_panel`, `caption_section`, `subset_overrides`, `mv_formula_catalog`, `mv_formula_confirm`, `results_interpret`, `export_figure_pub_controls`, `confidence_control`) into `catalog.tsv` across locales in a follow-up? 3. Enumerate all v0.5.0..HEAD persisted fields in `docs/file-formats.md` Schema v18/v19 notes?
Not done: Pre-v0.5.0 surfaces (intentionally out of scope; class marked `partial`), per-frame `compile_graph` caching in `caption_section.rs`, and the 3 maintainer-decision items above.
Next class: fresh-recalc
```
