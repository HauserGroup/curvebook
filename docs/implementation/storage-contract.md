# Pre-1.0 Storage Contract (`R38.2`)

> **Tier 3 internal engineering contract.** Authoritative persistence decision for Wave 2 adopting items before `v1.0.0-rc.1`. Governs `.curvebook`, `.curvebook.d/`, and `.cbtemplate` schema evolution on top of [Persisted File Formats & Versioning](../file-formats.md). Each adopting item implements its own approved change; **R38.2 does not bump `CURRENT_SCHEMA_VERSION` or add speculative fields ahead of callers.**

**Adopting Wave 2 items:** `R38.7`, `R38.9`, `R38.41`, `R39.2`, `R39.6`, `R39.7`, `R39.11`, `R39.13`, `R39.18`, `R39.23`, `R39.25`, `R39.26`, `R39.34` (plus pairing under `R39.8` and `1.x` additive collision checks for `R38.28`, `R38.29`, and `R40.65`).

**Cite this contract via:** `git show docs/R38.2-pre10-storage-contract:docs/implementation/storage-contract.md` (until merged).

---

## 1. Live Baseline & Non-Negotiable Migration Rules

- **Live native archive schema:** `CURRENT_SCHEMA_VERSION = 20` (`crates/doc/src/error.rs`, adding `R38.7` `DataSheet::study_design` in `v18`, consolidating `R40.70` `FileConstantKind::{SaveDate, SheetName}` + `R40.61` `ArchiveManifest::template_metadata` in `v19`, and canonicalizing six retired legacy duplicate fields in `v20` via `crates/format-core/src/archive/migration_v20.rs`), `MIGRATION_STEPS` (`crates/format-core/src/archive/migration.rs`, length compile-time-asserted equal to `CURRENT_SCHEMA_VERSION`), `FIRST_TYPED_COMPATIBLE_SCHEMA_VERSION = 20`.
- **Independent sidecar versions:** `CURRENT_PLATE_MAP_VERSION = 1` (`crates/format/src/plate.rs`), `CURRENT_PREFERENCES_VERSION = 1` (`crates/format/src/versioned.rs`), `CURRENT_JOURNAL_VERSION = 2` and `CURRENT_LOCK_VERSION = 1` (`crates/format/src/recovery/mod.rs`). Changes limited to sidecars or transient UI state **must not** bump `CURRENT_SCHEMA_VERSION`.
- **Sequential additive steps only:**
  1. **Never reopen a released schema step (`v0..=v20`)** to insert, remove, or reinterpret fields. Existing files written by a released step must always migrate forward through the exact transformation that shipped for that version.
  2. Each adopting PR that adds persisted fields either appends a sequential `from_version -> from_version + 1` `VersionStep` to `MIGRATION_STEPS` (bumping `CURRENT_SCHEMA_VERSION` and regenerating `docs/schemas/*.schema.json` via `cargo xtask schemas`) or batches cleanly into a coordinated single pre-1.0 step agreed before merge.
  3. **Validation modes:** Load, migration, and import paths validate with `ValidationMode::Normalize` (warning on recoverable anomalies); save, export, and live engine mutation paths validate with `ValidationMode::Strict`.
  4. **Forward refusal & overwrite protection:** Any archive with `schema_version > CURRENT_SCHEMA_VERSION` fails cleanly with `FormatError::UnsupportedSchemaVersion { version, max_supported }`. Savers inspect existing target headers via `ensure_existing_archive_not_newer_bytes` (or unpacked-dir equivalent) and refuse to overwrite newer files.
  5. **Atomic persistence:** All replace-style writes go through `curvebook_platform::fs::write_atomic` / `write_atomic_guarded` (`docs/pitfalls.md` #5).
  6. **No silent shifts & no sentinel defaults:** Explicit overrides persist as `Option<T>` or explicit flag structs—never default-value sentinels (`docs/pitfalls.md` #34). Missing or deleted references poison rather than silently rebinding (`docs/pitfalls.md` #35).

---

## 2. Settled Pre-1.0 Schema Contract (By Domain & Owner)

Status legend: **Shipped (`v17`)** = present in current `crates/doc` types; **Planned** = contract settled here, implemented by the named owner in its own PR.

### 2.1 Direction, Reference & Pairing

| Field / Seam | Owning Type | Rust Type & Status | Omitted / Legacy Default | New-Analysis Default | Owner | Migration & Refusal Rule |
|---|---|---|---|---|---|---|
| `alternative` | `TwoGroupSpec` (`crates/doc/src/analysis/biostats.rs`) | `Option<AlternativeHypothesis>` (**Shipped v17**) | `None` (`two_tailed: true -> TwoSided`, `two_tailed: false -> Greater`) | Explicit `Some(TwoSided \| Greater \| Less)` | `R39.7` | Never branch on observed sample sign (`pitfalls.md` #10). Reject unknown enum variants. |
| `difference_direction` | `TwoGroupSpec`, `NestedAnalysisSpec`, `MultipleRowTestsSpec` | `Option<DifferenceDirection>` (`FirstMinusSecond \| SecondMinusFirst`) (**Planned**, `#[serde(default)]`) | `None` (historic `A - B` order) | Explicit choice matching UI selector | `R39.7` | Additive optional field; reversing twice must recover identical estimates and negated/inverted limits; report undefined reciprocals cleanly. |
| `reference_group` | `OneWayAnovaSpec`, `SurvivalAnalysisSpec::KaplanMeier` | `Option<StableGroupRef>` (backed by `LevelNumbering` / column index) (**Planned**, `#[serde(default)]`) | `None` (historic reference/cohort order) | Explicit selected cohort/group | `R39.7` | Keep historic direction on reopen. Missing target poisons reference with typed error; never clamp to `0`. |
| `abnormal_direction` | `RocSpec` (`crates/doc/src/analysis/biostats_anova.rs`) | `RocAbnormalDirection` (`HigherIsPositive \| LowerIsPositive`) (**Planned**, `#[serde(default)]`) | `HigherIsPositive` | `HigherIsPositive` (prespecified) | `R39.13` | Never auto-flip when observed `AUC < 0.5`; surface non-blocking note only. Reject unknown variant. |
| `evaluation_scope` | `RocSpec` / `ResultSheet` metadata | `RocEvaluationScope` (`ApparentInSample \| ExternalValidation`) (**Planned**, `#[serde(default)]`) | `ApparentInSample` when unknown/legacy logistic ROC | Explicit per caller | `R39.13` | Suppress inferential CI and *P*-value for apparent in-sample scores and constant predictions; report explicit reason. |
| `subject_variable` | `TwoGroupSpec` (`MultipleVariables` tables) | `Option<usize>` (zero-based MV column index) (**Planned**, `#[serde(default)]`) | `None` (row-order or unpaired) | `None` unless user selects Subject ID | `R39.8` | Additive optional field; remap exhaustively on column reorder/delete (`crates/doc/src/remap.rs`). Poison when column disappears or duplicate/missing IDs violate pairing. |

### 2.2 Model Inputs & Validation

| Field / Seam | Owning Type | Rust Type & Status | Omitted / Legacy Default | New-Analysis Default | Owner | Migration & Refusal Rule |
|---|---|---|---|---|---|---|
| `missing_sentinels`, `excluded_sentinels`, `filter_pattern` | `ImportFilterSpec` (`crates/doc/src/link_types.rs`) | `Vec<String>`, `Vec<String>` (**Planned**), `Option<String>` (`missing_sentinels` & `filter_pattern` **Shipped v17**) | Empty vec / `None` (built-in `default_missing_sentinels`) | Explicit separate Missing vs Excluded lists | `R39.2` | Single mapping across paste, file import, and linked refresh (`pitfalls.md` #37). Reject overlapping/conflicting tokens between lists. Raw detection-limit text stays `CellValue::Text` flagged for review pending `R38.28`—never silently mapped to missing, excluded, or `0.0`. |
| `confidence_level` | `AnalysisSpec` (`crates/doc/src/analysis.rs`) | `ConfidenceLevel` (`crates/math/src/pvalue.rs`) (**Shipped v17**) | `95.0` | `95.0` (`[0.01, 99.99]` percent) | `R39.6` | Refuse `< 0.01`, `> 99.99`, `0`, `100`, `NaN`, `±Inf` without clamping (`DocError::InvalidConfidenceLevel`). Round-trip `90.0` and `99.9` identically under `dot_comma` and `comma_semicolon` locales. |
| `null_proportion` | `ContingencySpec` (`crates/doc/src/analysis/biostats_anova.rs`) | `Option<f64>` (**Shipped v17**) | `None` (`0.5`) | Explicit `p_0` in `(0, 1)` | `R39.11` | Refuse `<= 0.0`, `>= 1.0`, or non-finite values. |
| `expected_proportions` + `expected_input_mode` | `ContingencySpec` | `Option<Vec<f64>>` (**Shipped v17**) + `Option<ExpectedInputMode>` (`Equal \| Proportions \| Counts`) (**Planned**, `#[serde(default)]`) | `None` (uniform `1/k` / normalized weights) | Explicit user choice | `R39.11` | Refuse zero, negative, non-finite, or mismatched-length vectors. Retain entered counts for reporting when mode is `Counts`. Explain undefined effect limits on sparse cells. |
| Fit precision classification | `ResultSheet` / fitted curve metadata | Typed fit-classification enum (`PositiveDf \| ExactZeroResidual \| SaturatedZeroDf \| NearExactNoisy \| Underdetermined \| BoundActive \| Ambiguous \| Robust`) (**Planned**, `#[serde(default)]`) | `None` (unknown/legacy; never synthesized as `"Perfect"`) | Recorded from `R39.30` source check | `R39.18` | Never classify `df == 0` alone as a perfect fit. Suppress unsupported SE, bands, and comparisons at source; propagate identically through persistence, reports, charts, and exports. |
| `status_codes` (`SurvivalStatusCodes`) + `treat_other_as` | `SurvivalAnalysisSpec::{KaplanMeier, CoxProportionalHazards}` (`crates/doc/src/analysis/biostats_anova.rs`) | `Option<SurvivalStatusCodes>` (**Shipped; canonical in `v20`**, retiring `SurvivalAnalysisSpec::{event_code, censored_code}` while keeping `SurvivalTable::{event_code, censored_code}` and `CompetingRisksSpec::censored_code`) | `event = 1.0`, `censored = 0.0`, `Exclude` (`v19 -> v20` promotes legacy numeric codes into `status_codes`) | Explicit typed codes | `R39.23` | Preserve existing numeric codes on reopen verbatim. Reject collisions (`event == censored`, empty/whitespace-only text). Account explicitly for blanks, unknown codes, and negative times (`t < 0`). |
| `allocation_ratio`, `sample_size`, `sample_size_group2`, `sd`, `sd_group2` | `PowerAnalysisSpec` (`crates/doc/src/analysis/power.rs`) | `f64` / `Option<f64>` (**Shipped v17**) | `allocation_ratio = 1.0`, `sd_group2 = None` (single pooled SD) | Same; UI exposes allocation + pooled SD | `R39.25` | No new shadow fields required. Reject `allocation_ratio <= 0`, non-finite values, or `sd <= 0`. Recover exact inputs and group sizes on reopen. |

### 2.3 Seeds & Deterministic Reproducibility

| Field / Seam | Owning Type | Rust Type & Status | Omitted / Legacy Default | New-Analysis Default | Owner | Migration & Refusal Rule |
|---|---|---|---|---|---|---|
| `seed` + `simulation_mode` | `TransformAnalysisSpec::Simulate` (`crates/doc/src/analysis/transforms.rs`) | `seed: u64`, `simulation_mode: Option<SimulationMode>` (`XyCurve`, `Column`, `Contingency2x2`) (**Shipped v17**) | `simulation_mode: None -> XyCurve`; existing `u64` seed preserved verbatim | Drawn JS-safe seed in `1..=2^53 - 1` (`BootstrapCiSpec::MAX_SEED`) | `R39.26` | **`project.recalculate` MUST reuse the stored seed deterministically** (never redraw). Legacy saved seeds (`0` or `> 2^53 - 1`) remain valid on reopen so saved tables never shift silently; new/desktop re-seed actions draw within `1..=2^53 - 1`. Keep Monte Carlo out of desktop setup. |
| `permutation_seed` / `bootstrap_ci.seed` | `TwoGroupSpec`, `BootstrapCiSpec`, `EstimationPlotSpec` | `Option<u64>` / `u64` (**Shipped v17**) | `None` (deterministic default) / stored `u64` | Explicit `1..=2^53 - 1` | Existing (`v10`) | Already validated against `BootstrapCiSpec::MAX_SEED` in `crates/doc/src/graph/validation.rs`. |

### 2.4 Calculation Provenance

| Field / Seam | Owning Type | Rust Type & Status | Omitted / Legacy Default | New-Analysis Default | Owner | Migration & Refusal Rule |
|---|---|---|---|---|---|---|
| `provenance` | `ResultSheet` (`crates/doc/src/result/mod.rs`) | `ResultProvenance` (`Computed \| Imported { source_format, original_kind_label, reason }`) (**Shipped v17**) | `Computed` | `Computed` (native) / `Imported` (external) | Existing (`v9`) | Never relabel `Imported` as `Computed`; strip `Imported` sheets in `.cbtemplate`. |
| `frozen` & `status` | `ResultSheet` | `bool` & `ResultStatus::{Dirty, UpToDate, Imported, ImportedStale, FrozenStale, Failed}` (**Shipped v17**) | `false`, `Dirty` | `false`, `Dirty` | Existing (`v14`) | Saving never clears `frozen` or converts `FrozenStale` back to `UpToDate`. |
| `producer_revision` | `ResultSheet` (`crates/doc/src/result/mod.rs`) | `Option<ProducerRevision>` (`{ app_version: String, schema_version: u32, revision_id: Option<String> }`) (**Planned**, `#[serde(default, skip_serializing_if = "Option::is_none")]`) | `None` (unknown historical producer) | Populated **only** on successful native calculation | `R39.34` | **Critical invariant:** Saving a project from a newer binary **MUST NOT** fill or overwrite `producer_revision` on un-recalculated, unknown, imported, or frozen results. Reopening never rewrites stored estimates. Distinguish historical calculation advisories from `F2.11` live-rendering corrections. |

### 2.5 Preserved Old Defaults (`v0..=v17` Invariants)

Reopening older files MUST preserve every historical default recorded in `MIGRATION_STEPS` and `serde(default)` hooks:

| Setting | Legacy / Omitted Value on Reopen | New-Item Default (`v17`) |
|---|---|---|
| `AnalysisSpec::show_significance_stars` | `true` (`v10 -> v11`) | `false` |
| `PairwiseBracketSpec::label_mode` | `SummaryStars` (`v10 -> v11`) | `NumericPOrQ` |
| `GraphSpec::figure_style.profile` & `LayoutSpec::style_profile` | `UnifiedV1` (pre-1.0 `LegacyV1` retired; `"LegacyV1"` read alias maps to `UnifiedV1`; `v11 -> v12` materializes `360 × 260 pt` canvas if unset, explicit title visibility, and `small_n = Show` on existing error bars) | `UnifiedV1` |
| `TwoGroupSpec::method` / `OneWayAnovaSpec::method` | `UnpairedT` / `OrdinaryAnova` (`v12 -> v13`) | `WelchT` / `WelchAnova` |
| `MultipleRowTestsSpec::assume_equal_sd` | `true` (`serde default_true`) | `false` |
| `GraphSpec::rasterize_dense_scatter_threshold` | `Some(0)` disabled (`v13 -> v14`) | `None` (auto under `UnifiedV1`) |
| `ColorChannelMapping::Continuous::center` | `None` (`[min, max]` mapping, `v13 -> v14`) | Explicit or `None` |
| `ErrorBarSpec::small_n` | `SmallNErrorBars::BeforeSchema16` (omitted on re-save) | `Omit` (app default) or `Show` (user choice) |
| `GraphStyleSnapshot::palette` (omitted) | `OkabeIto` (`v16 -> v17`) | `Curvebook` (always serialized explicitly) |
| `TwoGroupSpec::multiplicity` | `MultiplicityMethod::None` (`v16 -> v17`) | `HolmBonferroni` (multi-column one-sample) |
| `FactorialAnovaSpec::all_pairs_factor` | `None` (full multi-factor post-hoc, `v16 -> v17`) | `None` unless opted in |
| `AreaUnderCurveSpec::replicate_mode` | `RowMeanOnly` (or `IndependentCohortsBailer` when legacy `independent_time_points: true` is migrated in `v19 -> v20`) | Explicit `AucReplicateMode` |

---

## 3. Minimum Persistent Facts (Compact, Non-Duplicated)

Raw source rows are **never** copied per plotted mark, bracket, or caption span. Every cross-surface link stores only compact stable identities so storage scales with `O(columns + spans + overrides)`, not `O(rows × marks)`.

### 3.1 Study Roles & Quantity Declarations (`R38.7`)

- **Attachment point:** Optional `study_design: Option<StudyDeclaration>` on `DataSheet` (`#[serde(default, skip_serializing_if = "Option::is_none")]`). Absent for ordinary tables with zero overhead.
- **Minimum fields:**
  - Role bindings referencing stable column identity (never bare display title): `allocation`, `block`, `parent`, `independent_unit`.
  - Quantity bindings: `quantity_label` / `units`, `reference_group` (stable level/column ref), `normalization_basis`.
  - Support unnamed groups, nested cultures, and day blocks without inventing dummy labels.
- **Invariants:**
  - Editing study declarations copies compatible defaults into **new** analyses only; it never retroactively mutates an existing `ResultSheet::analysis`.
  - Renaming or reordering columns updates bindings through `crates/doc/src/remap.rs`; removing a bound column flags a conflict explicitly rather than rebinding silently.
  - Undo/redo restores the prior declaration cleanly.

### 3.2 Author Edits in Live Captions (`R38.9`)

- **Attachment point:** Optional structured caption payload on `GraphSpec` / `LayoutItem` (`#[serde(default, skip_serializing_if = "Option::is_none")]`). Shares binding and invalidation rules with `R40.27` and `R40.70`.
- **Minimum span types (ordered `Vec<CaptionSpan>`):**
  1. `LinkedClause { clause_id, binding: StableFactRef }` — dynamic automatic clause regenerated on locale switch and data updates.
  2. `AuthorProse { text }` — verbatim author wording preserved untouched across locale switches and wording-only upgrades.
  3. `OverriddenFact { binding: StableFactRef, override_text, original_snapshot }` — author replacement of a bound fact, listed explicitly in export preflight.
  4. `ReviewState` — `{ last_reviewed_fingerprint, reminder_dismissed }` (kept strictly distinct: dismissing a reminder never certifies stale text; subsequent material edits re-flag it).
- **Invariants:**
  - A broken `binding` never relabels another group; dependent automatic clauses are omitted and affected author text is flagged for review without rewriting it.
  - Supports reset-to-automatic and single-transaction undo.

### 3.3 Stable Source Links (`R38.7`, `R38.9`, `R38.41`, `R39.34`)

- **Canonical identity types (already shipped in `crates/doc`):** `SheetId` (`Arc<str>`, hook-safe), `SourceCellId { sheet_id, row, col, subcol }`, `LevelNumbering { columns, levels }` (`crates/doc/src/analysis/level_numbering.rs`), `ComparedCell`, and `HookSource`.
- **Remapping & poisoning:** Every new field holding a `SheetId`, column index, or `LevelNumbering` must be handled exhaustively (no `_ =>` wildcard) in `remap_document_sheet_ids`, `remap_document_sheet_references`, `remap_analysis_kind_references`, and `crates/engine/src/cmd/table/convert/` (`docs/pitfalls.md` #18, #35). Missing targets poison cleanly rather than rebinding to index `0` or matching by title.
- **No duplicate rows:** Memory cost stays bounded by `O(active_bindings)` regardless of table row count.

### 3.4 Saved Appearance (`R38.41`)

- **Canonical cascade (already shipped in `crates/doc/src/figure_style.rs` & `crates/doc/src/graph/series.rs`):**
  `FigureStyleProfile (UnifiedV1; "LegacyV1" read alias) -> Named/Project style -> GraphSpec::figure_style -> SeriesSpec (with SeriesStyleOverrideFlags) -> Element Option<T> overrides`.
- **Invariants:**
  - Zero default-value sentinels: `None` means "inherit role", explicit `Some(v)` or flag `true` means "explicit override even when `v` equals a built-in default".
  - Style copies, subset edits, and resets apply atomically as one undoable engine transaction and never modify `DataSheet` cells, `ResultSheet` outputs, or `SeriesSpec::source_sheet_id`.
  - Greyscale and colour-vision previews remain transient (never overwrite saved palettes).

---

## 4. Transient Previews (Explicitly Excluded from Persistence)

The following state **MUST NOT** be serialized into `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `ProjectDocument`, or undo snapshots (`docs/pitfalls.md` #20, #36):

- Comparison previews (`Show difference`, reversed-direction preview, unmatched-dose gap inspection).
- Import and Paste Special preview drafts, live type-inference suggestions, and unconfirmed column overrides.
- Uncommitted dialog drafts, toggled-mode scratch values retained only while a modal remains open, and validation error flags.
- Hover tooltips, greyscale/CVD accessibility preview toggles, derived KDE/layout caches, and export-preflight composition previews.
- Inferred study-role noun suggestions prior to explicit user acceptance (`R38.8`).

---

## 5. Zero-Collision Additive `1.x` Migration Blueprint

Final physical layouts, crate choices, and memory/speed benchmarks are **deferred** to `R38.28`, `R38.29`, and `R40.65`. The table below proves each `1.x` extension fits additively on top of `v17` and planned pre-1.0 fields with **zero key, enum-variant, or semantic collision**:

| `1.x` Extension | Owner | Viable Additive Placement (No Reinterpretation of `v17` Cells) | Collision Check | Old-Reader Behaviour |
|---|---|---|---|---|
| **Reported bounds** (`< LOQ`, `> ULOQ`, unknown limit) | `R38.28` | Either sparse `DataSheet::value_bounds: Vec<CellBoundEntry>` (keyed by `(row, col, subcol)`, `#[serde(default, skip_serializing_if = "Vec::is_empty")]`) **or** additive `CellValue` variant; exact choice benchmarked in `R38.28`. Unknown-limit token stays distinct from measured `0.0` and numeric bounds; `Cell::excluded` remains orthogonal. | Field name `value_bounds` unused across `crates/doc`. Existing `Empty`, `Number(f64)`, `Text(String)` cells stay untouched. | `1.0` reader refuses `schema_version > V_1_0` with `UnsupportedSchemaVersion`; never misreads a bounded value as `0.0` or missing. |
| **Scheduled visits & imputation provenance** | `R38.29` | Separate `DataSheet::visit_schedule: Option<VisitSchedule>` (expected visit grid independent of measured cells, so missed visit ≠ unscheduled gap ≠ blank) and `DataSheet::imputation_provenance: Vec<ImputedCellRef>` referencing generating `(ResultSheetId, cell_coord)`. Sorting/copying updates or copies records by row/col remap without mutating raw measured cells. | Field names `visit_schedule` and `imputation_provenance` unused across `crates/doc`. | `1.0` reader refuses `schema_version > V_1_0` cleanly; never confuses imputed cells with raw observations. |
| **Civil dates & elapsed durations** | `R40.65` | Additive `XColumnMode::{CivilDates, ElapsedTime}`, `VariableRole::{Date, ElapsedTime}`, and `CellValue::{CivilDate, ElapsedTime, InvalidDate { raw }}`. Existing `XColumnMode::DateOrElapsedTime` stays readable verbatim for `1.0` and earlier files. OS-free pure-Rust crate (`time` or `jiff`, **never `chrono`**) gated by `cargo deny check` and `cargo xtask layers`. | Variant names unused across `crates/doc`. Existing `DateOrElapsedTime` and `Number`/`Text` variants are never renamed or reinterpreted. | `1.0` reader refuses `schema_version > V_1_0` cleanly; never coerces invalid dates to numbers or `Empty`. |

### 5.1 1.x Schema-Train Schedule & Admission Gate

- **Hard rule (`1.x` admission gate):** After `v1.0.0-rc.1`, no single-feature PR may bump `CURRENT_SCHEMA_VERSION` in isolation; every persisted `.curvebook` schema addition MUST join a scheduled schema train below.
- **Zero-schema / sidecar-only items (must never bump `.curvebook`):** `R41.*`, `R42.*`, `R26.12`, `R36.16`, `R30.9`, `R40.62` (`.cbeqgroup`), `R40.61` shared-folder paths (`preferences.json`), `R40.68`, `R40.69`, `R40.71`, and `R40.72`.
- **Pre-1.0 frontload candidates (landed in `v19`, caller-backed before `R14.9`, zero speculative dead fields):**
  - `R40.70` (`CE-B19`, landed in `v19`): `FileConstantKind::{SaveDate, SheetName}`.
  - `R40.61` (`CE-B01`, landed in `v19`): `ArchiveManifest::template_metadata: Option<TemplateMetadata>`.
- **Train 1 (`V_1_0 + 1`) — Core Data-Model & Post-Estimation Train:**
  - Data-model extensions: `R38.28` (reported bounds), `R38.29` (scheduled visits & imputation provenance), `R40.65`–`R40.67` (civil dates & elapsed durations).
  - Post-estimation & contrast specs: `R40.9`, `R40.40`, and `R40.73` (unified `ReferenceGrid` + linear-contrast engine).
  - Graph, axis, style & heatmap spec additions: `R40.47`, `R40.52`, `R40.60`, `R40.58`, and `R31.9`.
  - Minor analysis-spec additions: `R40.5`, `R40.26`, `R40.28`–`R40.29`, and `R34.6`–`R34.7`.
- **Train 2 (`V_1_0 + 2`) — Specialist Domain Extensions (deferred):** `R17.8` (OpenReadout plate reads), `R26.17` (two-stage curve comparison), `R26.18` (GPCR ligand-bias workflow), and `R17.15` (Gating-ML 2.0 gating record).
- **Downgrade-writing policy:** Automatic minimum-schema-version downgrade writing remains deferred and prototype-gated per [`docs/specs/04-1x-compatibility-and-extensibility.md`](../specs/04-1x-compatibility-and-extensibility.md#61-versioned-schema-evolution--conservative-writer-policy) §6.1.

---

## 6. Verification & Refusal Fixtures

Focused automated coverage lives inside the owning crates' canonical integration suites (no extra top-level `tests/*.rs` binaries or wave-named files):

- `crates/doc/tests/doc_suite/error_and_schema.rs`:
  - `default_specs_always_emit_explicit_method_multiplicity_and_error_bar_metric_keys` — serialized explicit keys on `TwoGroupSpec`, `OneWayAnovaSpec`, `ErrorBarSpec`, `RocSpec`, and `AnalysisSpec`.
  - `explicit_legacy_default_specs_deserialize_without_consulting_rust_defaults` — legacy defaults stay intact without consulting new Rust defaults.
  - `pre10_storage_contract_sort_copy_and_memory_footprint` — exercises `LevelNumbering` rename and sorted/reordered reference tracking via `settle_spec_level_references`, sheet cloning + `remap_document_sheet_ids`, `ConfidenceLevel` boundary refusals (`0`, `100`, `< 0.01`, `> 99.99`, `NaN`, `Inf`) and exact `90.0`/`99.9` round-trip, and verifies graph/result link metadata does not multiply serialized size by row count.
- `crates/format/tests/format_suite/release_compat.rs`:
  - `release_compat_fixtures_open_save_and_reopen_identically` & `v030_archive_folder_and_template_keep_every_stored_value` — real historical archive migration (`alpha.1`–`alpha.4`, `v0.3.0`).
  - `storage_contract_migration_future_refusal_and_reopen_preserves_legacy_defaults` — tests representative `v17` direction, model inputs, seeds, provenance, frozen status, and `UnifiedV1` figure-style preservation (including `"LegacyV1"` serde alias compatibility) across `v16 -> v17` migration, copy + reopen idempotency, and future-schema (`CURRENT_SCHEMA_VERSION + 1`) refusal on open **and** overwrite preflight (`ensure_existing_archive_not_newer_bytes`) when carrying hypothetical additive `1.x` fields.
- Schema snapshot parity: `crates/format/tests/format_suite/schemas_doc_parity.rs` and `cargo xtask schemas --check`.

*Note:* Future adopting items implementing `v18+` must add minimal golden fixtures for their own shipped version tag following `docs/file-formats.md` §3.
