# Feature Scope: Turning CurveBook's Pedagogy Philosophy into Software

> **Placeholder scope (post-`1.0.0` horizon).** Intentionally unpopulated until literature triage in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md) yields adopted positions in [`pedagogy-philosophy.md`](pedagogy-philosophy.md). Do not schedule or claim work from this file before adoption.

## Guardrails

- **Evidence before scope:** Waves and feature tables will be derived from adopted positions in [`pedagogy-philosophy.md`](pedagogy-philosophy.md), not pre-committed ahead of literature triage.
- **Post-`1.0.0` timing:** Nothing here blocks `1.0.0-rc.1` or `1.0.0`.
- **Zero added complexity on the happy path (`DP2.5`):** Any future Mode 2 (learning *while using* the tool) additions must avoid adding clicks, banners, or chrome for scientists who do not ask for them.
- **Clean separation of Mode 2 vs. Mode 3:** Ambient research aids and opt-in teaching/study materials stay cleanly separated so everyday research workspaces remain quiet.
- **No duplication of sibling scopes:** Coordinate with [`design-philosophy-scope.md`](design-philosophy-scope.md), [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md), and [`visualisation-philosophy-scope.md`](visualisation-philosophy-scope.md) rather than duplicating their work.
- **Built-in example storage scaling:** Keep `crates/engine/src/examples.rs` in Rust while the built-in set stays around ~10–15 examples (preserving compile-time spec checks before `1.0.0`). Move to declarative data files (compressed `.curvebook` or compact JSON recipes under `assets/examples/`, tracked in `ASSETS.md`) only if Mode 3 scales past ~15–25 examples, where they also double as forward-migration tests.
- **Light revisit of `documentation-design.md`:** Do not rewrite [`documentation-design.md`](documentation-design.md); codify bidirectional `Example ↔ Tutorial ↔ Reference` handoffs during `R12.21`, and link its header to [`pedagogy-philosophy.md`](pedagogy-philosophy.md) once this philosophy is adopted.

---

## Waves

*To be populated after [`pedagogy-philosophy.md`](pedagogy-philosophy.md) is adopted.*

---

## Out of scope / non-goals

*To be populated alongside adopted positions and decisions.*
