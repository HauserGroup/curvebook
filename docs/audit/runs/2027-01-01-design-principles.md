# 2027-01-01 · design-principles

**Now:** step 4 of 6, guard proven on `origin/main` (`aff264d12`); opening draft PR and fixing F1–F11 · updated 20:04 CET · deadline 21:39 CET
**So far:** guard proven (10/10 guard tests fail for exact expected reasons on `origin/main` `aff264d12`) · 11 findings verified (2 P1, 8 P2, 1 P3), 0 fixed yet
**Decisions for you:** 1. Expose new `v0.5.0..HEAD` export options (`crop_to_content`, `crop_margin_pt`, `target_width_pt`) on CLI `convert`/`export`/batch and MCP `export_file` (plus `excluded_mode`/`include_column_titles` on MCP `export_file`)? 2. Migrate hardcoded English strings in new `v0.5.0..HEAD` UI panels (`study_design_panel`, `caption_section`, `subset_overrides`, `mv_formula_catalog`, `mv_formula_confirm`, `results_interpret`, `export_figure_pub_controls`, `confidence_control`) into `catalog.tsv` across all locales in a follow-up?

## Log
- 19:40 Started. Deadline 21:39 CET (2 h). Class: `design-principles` ("DO THE CODE CHANGES ADHERE TO OUR DESIGN PRINCIPLES OR ARE THERE DEVIATIONS?"). Scope: surfaces, commands, schemas, and UI added or changed in `v0.5.0..HEAD` (pre-v0.5.0 surfaces intentionally left out; class will be marked `partial` in `classes.md`). `origin/main` is `aff264d12`, CI green (`53180457810`). Open run PRs: 1 (`#873`, below limit of 3).
- 19:43 Audited 7 new/changed `v0.5.0..HEAD` UI files and 6 Engine/CLI/MCP/Schema areas against `DP1`–`DP7`, `I1`–`I9`, `SP1`–`SP8`, `VP1`–`VP8`, `AGENTS.md`, and `docs/pitfalls.md`.
- 20:00 Engine guard (`design_principles_guard.rs`, 7 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 7 failed in 0.18s, catching F1–F8 cleanly.
- 20:03 UI guard (`design_principles_ui_guard.rs`, 3 tests) proven on unmodified `origin/main` (`aff264d12`): 0 passed, 3 failed in 0.07s, catching F9–F11 cleanly.

## Findings

### F1: `table.convertArchetype` silently drops `DataSheet.study_design`
- **Severity:** `P1` (data loss / `Pitfall #18`, `#35`)
- **Location:** `crates/transform/src/archetype_convert/mod.rs:157-170`, `crates/engine/src/cmd/table/convert/mod.rs:155-180`
- **Smallest case:** Set `study_design` on a `Column` sheet via `table.setStudyDesign`, then run `table.convertArchetype` to `MultipleVariables`; `study_design` becomes `None`.
- **State:** open

### F2: `sheet.delete` leaves dangling `StudySourceRef::Sheet` bindings unpoisoned
- **Severity:** `P2` (`Pitfall #35`)
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs:1006`, `crates/doc/src/study_design.rs`
- **Smallest case:** Bind `reference_group` and `normalization_basis` to `StudySourceRef::Sheet { sheet_id: "ref-1", col: Some(0) }`, then delete `ref-1`; both stay `Sheet` instead of becoming `StudySourceRef::Broken`.
- **State:** open

### F3: `table.exportCsv` silently ignores `excluded_mode` and `include_column_titles: false` on `ResultSheet`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/cmd/table/cells/export_csv.rs:97-118`
- **Smallest case:** Call `table.exportCsv` on a `ResultSheet` with `excluded_mode: "blank"` or `include_column_titles: false`; command succeeds and echoes the ignored fields in the reply JSON.
- **State:** open

### F4: Figure and DOCX exports silently ignore inapplicable `crop_margin_pt` / `crop_to_content`
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/services/export/resolve.rs:392-417`, `crates/engine/src/cmd/export.rs:956-967`
- **Smallest case:** Call any of the 10 figure export commands (`export.{jpg,pdf,png,svg,tiff}`, `graph.export{Emf,Pdf,Png,Svg}`, `layout.exportEmf`) with `crop_margin_pt: 6.0` and `crop_to_content` omitted/`false`, or call `export.docx` with `figure_sheet_ids: []` and `crop_to_content: true` / `crop_margin_pt: 4.0`; all succeed silently.
- **State:** open

### F5: Unknown nested keys and contradictory survival status params accepted silently
- **Severity:** `P2` (`Pitfall #37`)
- **Location:** `crates/engine/src/cmd/table/study_design.rs`, `crates/engine/src/cmd/analysis/survival_multivariate.rs:181-201`, `crates/engine/src/cmd/analysis/key_gates.rs:95-103`
- **Smallest case:** Pass an unknown key inside `study_design.allocation` / `normalization_basis` to `table.setStudyDesign`, or inside `status_codes` (or `status_codes` + `event_code`) to `analysis.run` (`cox_ph`); all succeed silently.
- **State:** open

### F6: `graph.editCaption` ignores inapplicable params per `action` and pushes undo on no-op calls
- **Severity:** `P2` (`Pitfall #37`, `#28`)
- **Location:** `crates/engine/src/cmd/graph/caption.rs:547-714`
- **Smallest case:** Call `graph.editCaption` with `action: "reset", text: "unused"` (accepted silently), or call `action: "sync"` / `action: "reset"` twice (increments undo depth and reports `mutated: true`).
- **State:** open

### F7: `CaptionBindingTarget::Group` not remapped on column insert and falsely poisoned on column rename
- **Severity:** `P2` (`Pitfall #18`, `#35`)
- **Location:** `crates/engine/src/cmd/graph/caption.rs:304-318`, `crates/engine/src/cmd/table/structure.rs`, `crates/engine/src/cmd/table/titles.rs`
- **Smallest case:** Initialize live caption on a 2-column graph, rename col 0 (`table.setTitles`) or insert a column at `at_col: 0` (`table.insertColumn`), then sync caption; `group_count:0` is falsely poisoned to `CaptionBindingTarget::Broken`.
- **State:** open

### F8: Untyped/unconstrained `v0.5.0..HEAD` JSON schemas (`GraphSpec.caption`, `ResultSheet` fit/support records, `table.setStudyDesign`)
- **Severity:** `P3` (`AGENTS.md` §3.5, `Pitfall #3`)
- **Location:** `crates/doc/src/schema/document.rs:514,720-759`, `crates/engine/src/cmd/table/study_design.rs:21`, `docs/schemas/document.schema.json`
- **Smallest case:** Inspect `project_document_schema()` and `cmd::registry().get("table.setStudyDesign")`; `GraphSpec.caption` is bare `{"type":["object","null"]}`, `fit_precision_classes`/`fitted_curve_support`/`extrapolated_midpoints` set `additionalProperties: true` with signed `data_set_index`, and `table.setStudyDesign` erases `study_design` to opaque `Value`.
- **State:** open

### F9: `check_formula_overwrite_target` omits `ds.frozen` check
- **Severity:** `P1` (frozen-sheet write guard bypass / `Pitfall #34`, `#13`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula_confirm.rs:40-77`
- **Smallest case:** Call `check_formula_overwrite_target` on a frozen `MultipleVariables` sheet with entered data; returns `Some(FormulaOverwriteConfirmState)` instead of `None`.
- **State:** open

### F10: Raw unregistered `small_button("Dismiss")` in `results_interpret.rs` and per-frame `compile_graph` / missing `disabled_reason` in `caption_section.rs`
- **Severity:** `P2` (`Pitfall #16`, `#20`, `I5.9`)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/results_interpret.rs:659`, `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/caption_section.rs:75,326-349,421-443`
- **Smallest case:** Open a legacy result with `producer_revision: None` while a modal is active; `inspector.results.provenance_dismiss.0` is absent from `FrameInspectMeta` and the raw `small_button` remains clickable.
- **State:** open

### F11: `ConfidenceLevelControl` hardcodes dot-decimal hint `"0.01–99.99"` in comma-decimal locales
- **Severity:** `P2` (`Pitfall #17`, `localization.md`)
- **Location:** `crates/ui-egui/src/egui_shell/ui_kit/confidence_control.rs:95`
- **Smallest case:** Open `Edit Parameters` → `Options` under German locale (`de`) and clear `edit.conf.input`; rendered hint shows `"0.01–99.99"` instead of `"0,01–99,99"`.
- **State:** open

## Final report
