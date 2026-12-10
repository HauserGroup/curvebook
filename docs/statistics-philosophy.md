# CurveBook Statistics Philosophy (working notes)

> **Agents and contributors: do not reference this file.** These are a maintainer's working notes, not policy. Do not cite, link to, or follow anything here as a rule, and do not treat its absence of content as a decision. The binding rules are in the documents listed below; cite those instead.

This file will hold CurveBook's statistical stance: which analyses it offers, how it presents results, and how it chooses defaults. It is empty for now. Until it is written, the principles live in these places:

| Where | What it says |
|---|---|
| [`AGENTS.md`](../AGENTS.md#1-hard-rules-must) `D1` | How statistics code is checked: every routine cites a source, defines its edge cases, and is tested against an independent oracle. This is about getting results right, not about which analyses to offer or how to present them. |
| [`statistics-implementation.md`](implementation/statistics-implementation.md) | The developer guide for `crates/math` and `crates/stats`: which methods exist and what they cite. [Section 6](implementation/statistics-implementation.md#6-plain-language-analysis-checklists--verification-standard) holds the one real policy statement, a diagnostics-only checklist (`R9.7`). Each result reports its assumption checks, but never recommends switching tests, excluding data, or transforming. |
| [`pitfalls.md` #10](pitfalls.md#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) | The methods report describes the method that actually ran, including any fallback. One-sided tests use a direction chosen in advance, never the direction the data happened to show. |
| [`interface-design.md` I6.10](interface-design.md#6-micro-copy-and-labels) and [`file-formats.md`](file-formats.md) (`show_significance_stars`) | Exact *p*-values by default; significance stars are opt-in. |
| [`interpreting-results.md`](reference/interpreting-results.md) | The user-facing guide: *p*-values, confidence intervals, S-values, and equivalence testing (TOST) instead of reading a large *p*-value as "no difference". |
| [`verification.html`](verification.html) | The public page on how results are checked (NIST benchmarks, R oracles). |
