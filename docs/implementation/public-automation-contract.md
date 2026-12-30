# Public Result Keys & Automation Compatibility Contract (`R39.31`)

> **Tier 3 internal engineering contract.** Authoritative pre-1.0 compatibility inventory and power scalar-key decision for published commands, CLI subcommands, MCP tools, response fields, and hookable `ResultSheet` scalars. Preserves existing readers, batch pipelines, and saved `{{result:...}}` hooks across `1.x` without inventing duplicate statistics.

*(Display/rounding-note cleanup under `SC-B7.11` is deferred to `R40.25`; this contract locks the public compatibility surface ahead of `v1.0.0-rc.1`.)*

---

## 1. Published Surface Inventory (Canonical Sources of Truth)

CurveBook single-sources each published surface so this contract never duplicates mutable command or tool counts (`docs/pitfalls.md` #2, #3):

| Surface | Canonical Source & Generated Artifact | Public Entry Points | Compatibility Rule (`1.0` / `1.x`) |
|---|---|---|---|
| **Engine commands** | `crates/engine/src/cmd/mod.rs` (`cmd::registry()`) → [`docs/commands.md`](../commands.md) (`cargo xtask commands --check`) | `Session::execute`, CLI `<command-id>`, MCP `run_command`/`run_command_batch`, `--control` JSONL | Preserve published command IDs and canonical `snake_case` parameter keys. Prefer additive optional fields; breaking changes require a versioned route while preserving the earlier contract. |
| **CLI subcommands & flags** | `apps/curvebook-cli/src/cli_catalog.rs` | `info`, `audit`, `commands`, `<command-id>` (`direct-command`), `run`, `batch`, `convert`, `export`, `thumbnail`, `bench`, `perf`, `mcp` | Preserve subcommand names, `--in`/`--out`/`--json` flags (and `--workdir` where accepted, e.g. `batch`, `run`, direct commands, `mcp`), and structured exit codes (`0` OK, `1` runtime, `2` usage/schema/path escape, `130` interrupted). |
| **Batch manifest** | `crates/format/src/versioned.rs` → [`docs/schemas/batch-v1.schema.json`](../schemas/batch-v1.schema.json) | `curvebook.batch.v1` (`schema`, `template` \| `project`, `inputs`, `commands`, `exports`) | Preserve `"curvebook.batch.v1"` schema validation; reject unknown fields and unsupported `curvebook.batch.vN` versions. |
| **MCP core tools & toolsets** | `crates/mcp/src/tools/catalog.rs` (plus `UI_COMMANDS` in `crates/ui-nav/src/ui_commands/mod.rs`) | `create_project`, `inspect_project`, `audit_project`, `open_file`, `save_file`, `list_commands`, `run_command`, `run_command_batch`, `render_preview`, `export_file`, `list_toolsets`, `enable_toolset` *(plus optional per-command/GUI toolsets)* | Reject unknown keys (top-level and nested) and invalid enum values on every tool. Preserve response shapes below. |
| **Document & sidecar schemas** | `crates/format/src/schemas.rs` → `docs/schemas/*.schema.json` (`cargo xtask schemas --check`) | `archive-manifest`, `document`, `batch-v1`, `preferences`, `journal-record`, `plate-map` | Forward sequential migrations only (`docs/implementation/storage-contract.md`). |

### Key Result Response Fields (Frozen Shapes)

- **`curvebook-cli info --json`** (`apps/curvebook-cli/src/cmd_info.rs`):
  - Top-level: `file`, `format`, `schema_version`, `title`, `counts` (`tables`, `info_sheets`, `analyses`, `graphs`, `layouts`, `total_sheets`), `tables`, `info_sheets`, `analyses`, `graphs`, `layouts`, `warnings`.
  - Per entry in `analyses[]`: `id`, `title`, `source_sheet_id`, `status`, `provenance`, `scalars` (flat map `key -> f64`, finite entries), `scalar_entries` (array of `{ key, data_set_index, value, units }`), `tabs` (`id`, `title`, `kind`, `row_count`, `col_count`, `column_headers`, `row_labels`, `rows`), `fitted_curve_count`, `fitted_curves`.
- **MCP `inspect_project`** (`crates/mcp/src/tools/inspect.rs`):
  - Per result sheet (`analyses`): `section`, `id`, `title`, `source_sheet_id`, `status`, `tabs_count`, `scalars_count`, `scalars` (array of `{ key, data_set_index, value, units }`, omitted in `compact` detail and capped by `max_scalars`), `scalars_truncated`, `checklist_count` (plus `selected_data_sets`, `has_analyzable_data`, `pairwise_comparisons_count`, `fitted_curves_count`, `cell_details`, `upstream_dependencies` when applicable).

---

## 2. Hookable Scalar Lookup & Gating Semantics

Every consumer reading `ResultSheet::scalars` must follow these documented semantics:

| Reader | Dataset Scoping (`data_set_index`) | Status & Provenance Gating | Unstable / Non-Finite Filtering |
|---|---|---|---|
| **`ResultSheet::lookup_scalar(key, index)`** (`crates/doc/src/result/mod.rs`) | Case-insensitive trimmed key match. `None` matches first matching entry regardless of `data_set_index`; `Some(ds)` requires exact `s.data_set_index == Some(ds)` (**never** falls back to global `None` or another dataset). | Returns `None` unless `is_computed_readable()` (`UpToDate` or `FrozenStale`, and **not** `ResultProvenance::Imported`). `Dirty`, `Failed`, `Imported`, and `ImportedStale` always return `None`. | Filters out non-finite values (`NaN`/`±Inf`). |
| **Inline hooks `{{result:<sheet>:<key>}}` / `{{result:<sheet>:<ds>:<key>}}`** (`crates/chart-core/src/scales/template_hooks.rs`) | Unindexed token matches first finite non-masked scalar matching `key` case-insensitively. Indexed token checks exact `Some(ds)` first, then sheet-global `None` (never a different dataset `Some(other)`). | Requires `is_computed_readable()`; otherwise leaves the `{{result:...}}` token literal. | Filters non-finite values and masks unstable nonlinear parameters (`is_unstable_masked_scalar`). |
| **`curvebook-cli info --json`** (`apps/curvebook-cli/src/cmd_info.rs`) | `scalars` is a flat map (last finite entry wins on duplicate keys); `scalar_entries` preserves every `(key, data_set_index, value, units)` tuple verbatim. | Reads stored `res.scalars` alongside explicit `status` and `provenance` so inspection tooling sees raw state without hiding imported or frozen snapshots. | Omits non-finite values from `scalars` map. |
| **MCP `inspect_project`** (`crates/mcp/src/tools/inspect.rs`) | Emits `scalars_count` and full `scalars[]` tuples with `data_set_index` and `units` (bounded by `max_scalars`, setting `scalars_truncated: true` if truncated). | Exposes stored `scalars` alongside explicit `status` field. | Preserves emitted finite entries. |

---

## 3. Settled Public Power Key Semantics (`AchievedPower`, `SC-B7.11` Boundary)

Source: `crates/stats-power/src/power/sheet.rs` (`push_scalar` emissions).

**Decision (frozen before `v1.0.0-rc.1`):**
1. **`AchievedPower` MUST remain published as the canonical global (`data_set_index: None`) scalar key** holding `solved.achieved_power` (prospective power at the integer planned sample size `NPerGroup` / `NGroup2` / `TotalN`).
2. **No duplicate synonym scalar:** Do **not** add a second scalar key carrying the same value as `AchievedPower` solely for wording clarity, because duplicate keys inflate `scalars_count`, double-count in `scalar_entries`, and create ambiguous consumer lookups.
3. **Display-only cleanup deferred to `R40.25` (`SC-B7.11`):** Improved table labels and localized integer-rounding explanations belong strictly to display text / footnotes and MUST leave `AchievedPower` readable across reruns, batch extraction, JSON exports, and saved `{{result:<id>:AchievedPower}}` hooks.

Complete set of power `ResultSheet` scalar keys (all `data_set_index: None`, finite values only):
- **Always emitted:** `Alpha`, `EffectSize`, `NPerGroup`, `TotalN`, `AchievedPower`, `PowerAtContinuousN`, `ContinuousN`, `CriticalValue`, `NoncentralityParam`.
- **Conditionally emitted (when applicable to the design/target):** `TargetPower`, `RawEffectSize`, `NGroup2`, `ActualDf`, `ImpliedP2`, `CohensH`, `ImpliedRSquared`, `RequiredEvents`, `PooledEventProb`, `AssumedTrueEffect`, `DesignStandardError`, `DesignPower`, `TypeSErrorRate`, `ExaggerationRatio`.

*(Distinct meaning note: `AchievedPower` is evaluated at the rounded integer sample size `TotalN`, whereas `PowerAtContinuousN` is evaluated at the unrounded `ContinuousN` solution. They are distinct quantities, not duplicates.)*

---

## 4. Wire Alias Retirement & Conflicting-Alias Refusal

- **Live execution surfaces (Engine, CLI direct/run, MCP `run_command`/`run_command_batch`, `--control`):** Unknown keys and retired aliases (e.g., `id`/`new_title` on `sheet.rename`, `alpha` for `threshold` on `pvalue_stack`) are **rejected outright** with typed `BadInput` / `usage_error` (exit code `2` on CLI). Passing a retired alias alongside its canonical key is equally rejected.
- **Historical migrations (`ops.journal` `v1 -> v2`, `curvebook.batch.v1` via `crates/format/src/versioned.rs`):** Single retired aliases upgrade deterministically with deprecation warnings. **Conflicting duplicate alias + canonical keys** (for example supplying both `id` and `sheet_id`) are **rejected** with `FormatError::Json("conflicting duplicate fields ...")` rather than silently picking one.

---

## 5. Pinned Regression Tests

- `crates/engine/tests/core_suite/commands_doc_parity.rs` — `docs/commands.md` matches `cmd::registry()`.
- `crates/engine/tests/core_suite/typed_command_parity.rs`:
  - `public_power_keys_hook_lookup_gating_and_alias_conflicts` — verifies `AchievedPower` uniqueness and exact semantics on real `PowerAnalysis` run + rerun, `{{result:<id>:AchievedPower}}` hook resolution, exact dataset scoping vs global fallback, `Dirty`/`Failed`/`Imported`/`ImportedStale` refusal vs `FrozenStale` readability, and live alias conflict rejection.
- `crates/mcp/tests/mcp_suite/wire_contract_sweeps.rs`:
  - `inspect_project_preserves_achieved_power_key_and_rejects_conflicting_aliases` — pins `inspect_project` response keys, verifies `AchievedPower` appears exactly once with no duplicate statistic, and verifies conflicting alias+canonical params fail with typed `bad_input`.
- `apps/curvebook-cli/tests/cli_suite/release_compatibility.rs`:
  - `release_project_opens_recalculates_and_round_trips_and_batch_replays` — existing `R14.8` pinned archive + `batch.json` fixture.
  - `power_achieved_power_batch_extraction_hook_and_conflicting_alias_refusal` — end-to-end `curvebook-cli batch` + `info --json` + JSON export/re-export preserving `AchievedPower` and its saved hook, plus conflicting alias refusal in `curvebook.batch.v1`.
- `apps/curvebook-cli/tests/cli_suite/wire_alias_retirement.rs` — live vs persisted `ops.journal` v1 / `curvebook.batch.v1` retired-alias parity.
