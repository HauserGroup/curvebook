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
- **Finding IDs:** Sequential starting at `CB-1408` (`CB-001`–`CB-1407` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md)). Zero gaps or duplicates.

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

### Audit wave `70a9bb6d..770073d4` (Passes 1–4)

_Line numbers in this wave refer to `770073d4`. Scope: every non-moved line added or changed in `70a9bb6d..770073d4` (chiefly the #588 remediation commit `b1afc5be`, plus `594f3acd`, `770073d4`, and the `harfrust`/`vello_cpu` bumps), including a check of each wave-1 finding (`CB-1335`–`CB-1377`) that #588 marks as remediated; an incomplete fix is recorded as a new finding. Findings are appended here as each area is verified._

### Audit wave PRs `#590`–`#607` (`4674f475..bf3ec824`, Pass 1)

_Line numbers in this wave refer to `bf3ec824` unless a PR head SHA is given. Scope: every line added or changed by PRs #590–#607 as landed on `main` (`4674f475`, `c0dbbbbf`, `75b88be1`, `03f3da18`, `5776f9b7`, `43e6c4ff`, `330c8e5d`, `b5ab9799`, `3cf2a6fc`, `476f061e`, `f97764aa`, `90a9f231`, `fbeacf9e`, `89e8971c`, `1cab69bd`, `1ca823f0`, `7e269638`), the direct `main` commits `c64707f1` and `bf3ec824`, and open PR #607. Pass 1 only (bugs and unintended behaviour). Module-split PRs are checked for lines that were removed without reappearing. Findings are appended as each PR is audited._

#### PR #599 (`03f3da18`)

### CB-1408 — v13→v14 migration keeps the old `12.0 pt` protrusion-grid gutter sentinel as an explicit override
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/migration.rs:128` (`migrate_v13_to_v14`); `crates/doc/src/layout_grid.rs:152`; `crates/chart/src/multivariate_layout/protrusions.rs:623`
- **Evidence:** #599 turned `ProtrusionGridSpec::{col_gap_pt,row_gap_pt}` from `f64` (default `12.0`, always serialized, where `12.0` meant "inherit `LayoutSpec::{col,row}_gutter_pt`") into `Option<f64>` (`None` inherits). Every older file therefore stores `"col_gap_pt": 12.0`, which now deserializes as `Some(12.0)`. `migrate_v13_to_v14` strips the other v13 default sentinels (error bars, `bracket_step_pt`, CLD `offset_pt`) but never touches `layout_sheets[].spec.protrusion_grid`.
- **Trigger / Impact:** Open a pre-v14 layout whose layout gutter is not `12 pt` (e.g. `col_gutter_pt = 24`) with the protrusion grid enabled: the grid now uses `12 pt` gutters instead of the layout gutter it rendered with before, silently changing figure geometry; later edits to the layout gutter no longer reach the grid.
- **Suggested Fix:** In `migrate_v13_to_v14`, remove `protrusion_grid.col_gap_pt` / `row_gap_pt` when they equal `12.0` (within `1e-9`), and add a migration test with a non-default layout gutter.

### CB-1409 — Archetype conversion skips spec remapping for frozen result sheets, leaving stale column indices
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:197` (`remap_result_and_graph_dependents`)
- **Evidence:** #599 added `|| rs.frozen` to the skip condition, so a frozen result sheet's `analysis` column references and `eliminated_outliers[].col` are not passed through `remap_analysis_spec_for_conversion` / `plan.map_one`. The new pre-check in `exec_convert_archetype` only refuses conversions where a frozen result would be *broken*; results whose columns are merely renumbered pass the check and keep the old indices.
- **Trigger / Impact:** Freeze a result that analyses columns of a sheet, convert that sheet to an archetype whose column plan reorders/renumbers columns, then unfreeze: the recalculated analysis reads the wrong columns (and outlier exclusions point at the wrong column) with no warning — a wrong scientific result.
- **Suggested Fix:** Keep remapping the spec and outlier references for frozen sheets (they are references, not computed outputs), or refuse the conversion when any frozen result references the converted sheet.

### CB-1410 — Re-freezing an already frozen, stale result sheet fails with `Conflict`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs:114` (`set_sheet_frozen_typed`)
- **Evidence:** The new guard rejects `frozen == true` whenever `status != UpToDate`. A sheet that is already frozen and has become `FrozenStale` (the normal state after an upstream edit) fails the guard, so `sheet.freeze` is no longer idempotent.
- **Trigger / Impact:** A script or MCP agent that calls `sheet.freeze` on all results (or the GUI toggle state replaying freeze) gets `Conflict: cannot freeze result sheet … while its status is FrozenStale` for sheets that are already frozen.
- **Suggested Fix:** Return early (no-op success) when `rs.frozen` is already `true`, or allow `FrozenStale` when `rs.frozen`.
