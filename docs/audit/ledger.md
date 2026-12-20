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
