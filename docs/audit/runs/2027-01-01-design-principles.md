# 2027-01-01 · design-principles

**Now:** step 5 of 6, all 11 findings fixed and verified (10/10 guard tests + 232 engine lib + 12 same_everywhere + 143 doc tests passing); launching Reviewer and Blind Searcher · updated 20:07 CET · deadline 21:39 CET
**So far:** guard proven (10/10 guard tests failed for expected reasons on `origin/main` `aff264d12`) · 11 found (2 P1, 8 P2, 1 P3), 11 fixed · PR [#875](https://github.com/HauserGroup/curvebook/pull/875)
**Decisions for you:** 1. Expose new `v0.5.0..HEAD` export options (`crop_to_content`, `crop_margin_pt`, `target_width_pt`) on CLI `convert`/`export`/batch and MCP `export_file` (plus `excluded_mode`/`include_column_titles` on MCP `export_file`)? 2. Migrate hardcoded English strings in new `v0.5.0..HEAD` UI panels (`study_design_panel`, `caption_section`, `subset_overrides`, `mv_formula_catalog`, `mv_formula_confirm`, `results_interpret`, `export_figure_pub_controls`, `confidence_control`) into `catalog.tsv` across all locales in a follow-up?

## Log
- 19:40 Started. Deadline 21:39 CET (2 h). Class: `design-principles` ("DO THE CODE CHANGES ADHERE TO OUR DESIGN PRINCIPLES OR ARE THERE DEVIATIONS?"). Scope: surfaces, commands, schemas, and UI added or changed in `v0.5.0..HEAD` (pre-v0.5.0 surfaces intentionally left out; class will be marked `partial` in `classes.md`). `origin/main` is `aff264d12`, CI green (`53180457810`). Open run PRs: 1 (`#873`, below limit of 3).
- 19:43 Audited 7 new/changed `v0.5.0..HEAD` UI files and 6 Engine/CLI/MCP/Schema areas against `DP1`–`DP7`, `I1`–`I9`, `SP1`–`SP8`, `VP1`–`VP8`, `AGENTS.md`, and `docs/pitfalls.md`.
- 19:54 Engine guard (`design_principles_guard.rs`, 7 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 7 failed in 0.18s, catching F1–F8 cleanly.
- 19:55 UI guard (`design_principles_ui_guard.rs`, 3 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 3 failed in 0.07s, catching F9–F11 cleanly.
- 19:56 Pushed branch `bugfix/run-2027-01-01-design-principles` and opened draft PR [#875](https://github.com/HauserGroup/curvebook/pull/875).
- 20:03 Fixed F1–F11 across `curvebook-doc`, `curvebook-engine`, and `curvebook-ui-egui`. All 10 guard tests pass (7 engine in 0.01s, 3 UI in 0.20s).
- 20:05 Regenerated and verified `docs/schemas/document.schema.json` (`xtask schemas --check`, 6 files) and `docs/commands.md` (`xtask commands --check`, 155 commands).
- 20:06 Regression checks green: `curvebook-doc` (143 passed), `curvebook-engine --lib` (232 passed), `same_everywhere_guard` (12 passed).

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

### F3: `table.exportCsv` silently ignores `excluded_mode` and `include_column_titles: false` on `ResultSheet`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/cmd/table/cells/export_csv.rs:99-113`
- **Smallest case:** Call `table.exportCsv` on a `ResultSheet` with `excluded_mode: "blank"` or `include_column_titles: false`; command succeeded and echoed the ignored fields in the reply JSON.
- **State:** fixed (rejects explicit `excluded_mode` and `include_column_titles: false` on `ResultSheet` targets with `BadInput` and JSON pointers).

### F4: Figure and DOCX exports silently ignore inapplicable `crop_margin_pt` / `crop_to_content`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/services/export/resolve.rs:392-395`, `crates/engine/src/cmd/export.rs:962-968`
- **Smallest case:** Call any of the 10 figure export commands (`export.{jpg,pdf,png,svg,tiff}`, `graph.export{Emf,Pdf,Png,Svg}`, `layout.exportEmf`) with `crop_margin_pt: 6.0` and `crop_to_content` omitted/`false`, or call `export.docx` with `figure_sheet_ids: []` and `crop_to_content: true` / `crop_margin_pt: 4.0`.
- **State:** fixed (shared rejection in `resolve.rs` for all 10 figure export commands, plus empty-figures rejection in `exec_export_docx`).

### F5: Unknown nested keys and contradictory survival status params accepted silently
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/doc/src/study_design.rs`, `crates/doc/src/analysis/biostats_anova.rs:924`, `crates/engine/src/cmd/analysis/key_gates.rs:106-120`
- **Smallest case:** Pass an unknown key inside `study_design.allocation` / `normalization_basis` to `table.setStudyDesign`, or inside `status_codes` (or `status_codes` + `event_code`) to `analysis.run` (`cox_ph`/`kaplan_meier`).
- **State:** fixed (added `#[serde(deny_unknown_fields)]` on `StudyDeclaration`, `StudySourceRef`, `StudyNormalizationBasis`, `SurvivalStatusCodes`, and rejected contradictory `status_codes` + `event_code`/`censored_code` in `key_gates.rs`).

### F6: `graph.editCaption` ignores inapplicable params per `action` and pushes undo on no-op calls
- **Severity:** `P2` (`Pitfall #37`, `#28`)
- **Location:** `crates/engine/src/cmd/graph/caption.rs:547-740`
- **Smallest case:** Call `graph.editCaption` with `action: "reset", text: "unused"` (accepted silently), or call `action: "sync"` / `action: "reset"` twice (incremented undo depth and reported `mutated: true`).
- **State:** fixed (added per-action parameter validation with JSON pointers, and returned `CommandOutcome::read_only` when `desired_caption == snapshot.spec.caption`).

### F7: `CaptionBindingTarget::Group` falsely poisoned on column rename
- **Severity:** `P2` (`Pitfall #18`, `#35`)
- **Location:** `crates/doc/src/graph/caption.rs`, `crates/engine/src/cmd/table/titles.rs:858-895`
- **Smallest case:** Initialize live caption on a 2-column graph, rename col 0 (`table.setTitles`), then sync caption; `group_count:0` was falsely poisoned to `CaptionBindingTarget::Broken`.
- **State:** fixed (added `FigureCaptionSpec::rename_group_label` and wired it into `table.setTitles`).

### F8: Untyped/unconstrained `v0.5.0..HEAD` JSON schemas (`GraphSpec.caption`, `ResultSheet` fit/support records, `table.setStudyDesign`)
- **Severity:** `P3` (`AGENTS.md` §3.5, `Pitfall #3`)
- **Location:** `crates/doc/src/graph/caption.rs`, `crates/doc/src/schema/document.rs`, `crates/engine/src/cmd/table/study_design.rs`, `docs/schemas/document.schema.json`
- **Smallest case:** Inspect `project_document_schema()` and `cmd::registry().get("table.setStudyDesign")`; `GraphSpec.caption` was bare `{"type":["object","null"]}`, `fit_precision_classes`/`fitted_curve_support`/`extrapolated_midpoints` set `additionalProperties: true` with signed `data_set_index`, and `table.setStudyDesign` erased `study_design` to opaque `Value`.
- **State:** fixed (added typed `FigureCaptionSpec` schema, closed `additionalProperties: false` and `minimum: 0` on `data_set_index`, wired typed `study_declaration_param_schema` with inlined `SheetId`, and regenerated `docs/schemas/document.schema.json`).

### F9: `check_formula_overwrite_target` omits `ds.frozen` check
- **Severity:** `P1` (frozen-sheet write guard bypass / `Pitfall #34`, `#13`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula_confirm.rs:47-50`
- **Smallest case:** Call `check_formula_overwrite_target` on a frozen `MultipleVariables` sheet with entered data; returned `Some(FormulaOverwriteConfirmState)` instead of `None`.
- **State:** fixed (returns `None` when `ds.frozen`).

### F10: Raw unregistered `small_button("Dismiss")` in `results_interpret.rs` and missing `disabled_reason` in `caption_section.rs`
- **Severity:** `P2` (`Pitfall #16`, `I5.9`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/results_interpret.rs:646-660`, `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/caption_section.rs:334-350,438-455`
- **Smallest case:** Open a legacy result with `producer_revision: None` while a modal is active; `inspector.results.provenance_dismiss.0` was absent from `FrameInspectMeta` and the raw `small_button` remained clickable.
- **State:** fixed (replaced raw `small_button` with `ui_kit::egui_button` gated by `ctx_in.enabled`, registered in `FrameInspectMeta` with localized `disabled_reason` + hover tooltip; added `disabled_reason` + hover tooltip to both `caption_section.rs` prose textboxes).

### F11: `ConfidenceLevelControl` hardcodes dot-decimal hint `"0.01–99.99"` in comma-decimal locales
- **Severity:** `P2` (`Pitfall #17`, `localization.md`)
- **Location:** `crates/ui-egui/src/egui_shell/ui_kit/confidence_control.rs:90-97`
- **Smallest case:** Open `Edit Parameters` → `Options` under German locale (`de`) and clear `edit.conf.input`; rendered hint showed `"0.01–99.99"` instead of `"0,01–99,99"`.
- **State:** fixed (formats hint using `spec.decimal_separator`).

## Final report
