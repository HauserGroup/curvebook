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
