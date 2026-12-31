# Feature Scope: Turning CurveBook's Pedagogy Philosophy into Software

> **Draft product scope (post-`1.0.0` horizon).** Outlines what CurveBook could build in `1.1+` so the desktop interface, results, example projects, and manual realize the draft [`pedagogy-philosophy.md`](pedagogy-philosophy.md) without increasing perceived complexity for working scientists (`DP2.5`). Do not claim or schedule waves from this file until [`pedagogy-philosophy.md`](pedagogy-philosophy.md) is triaged and adopted.

CurveBook already ships strong ambient foundations: individual-point and estimation-plot defaults, linked residual diagnostics, explicit fitted-support vs. extrapolation styling, design-first analysis setup with zero setup *p*-values, bilingual Command Palette search, structured methods reports, and tiered scientist guides vs. technical references. This scope separates **ambient, pull-only research aids** (Mode 2: learning *while using* the tool) from **opt-in teaching & study materials** (Mode 3: learning *with* the tool) and **instrumental mastery** (Mode 1: learning *the* tool) so everyday research stays quiet.

```mermaid
flowchart LR
    T["Phase 0: Literature triage & adoption"]
    W1["Wave 1: Pull-only term scent & default rationales"]
    W2["Wave 2: Plain-language result reading & vocabulary sync"]
    W3["Wave 3: Curated single-concept example projects"]
    W4["Wave 4: Smooth GUI-to-template & automation ramp"]
    D["Explicit Non-Goals"]

    T --> W1 --> W2 --> W3 --> W4
    W4 -.-> D
```

---

## Guardrails

- **Post-`1.0.0` scheduling:** None of this scope blocks `1.0.0-rc.1` or `1.0.0`. Literature triage (`Phase 0`) and implementation waves belong to `1.1+`.
- **Zero added complexity on the happy path (`DP2.5`):** Every feature in this scope MUST pass the `DP2.5` litmus test — a scientist who never opens a definition, plain-language summary, or example project experiences zero extra clicks, zero popups, and zero extra chrome.
- **No duplication of sibling scopes:** Chrome hygiene and `R36.7` in-situ term-definition infrastructure live in [`design-philosophy-scope.md`](design-philosophy-scope.md); statistical defaults live in [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md); figure defaults live in [`visualisation-philosophy-scope.md`](visualisation-philosophy-scope.md). This scope coordinates with them rather than duplicating their work.
- **Strict clean-room & peer-to-peer copy:** All explanations, examples, and guides are written in CurveBook's own words with calm, collegial tone — never scolding, never patronizing, never inviting *p*-hacking.

---

## Candidate waves (provisional)

### Phase 0: Literature triage & adoption

- Read and triage the candidate reading queue in [`pedagogy-philosophy-sources.md#candidate-reading-queue`](pedagogy-philosophy-sources.md#candidate-reading-queue).
- Finalize `PP1`–`PP6`, resolve open questions in [`pedagogy-philosophy.md` §5](pedagogy-philosophy.md#5-open-questions--known-gaps-pre-adoption), and promote the spec from draft to adopted.
- Audit overlap with `DP2.4`, `DP5`, and [`documentation-design.md`](documentation-design.md) so each rule has one canonical home.

### Wave 1: Pull-only term scent & one-line default rationales

| Candidate feature | Scientists get | Provisional IDs |
|---|---|---|
| Just-in-time statistical term cards | Quiet hover/click scent on unfamiliar terms (*Holm–Šídák*, *Geisser–Greenhouse*, *Greenwood SE*, *AICc*, *ROUT Q*) opening a 2-line plain-language card ("what it is + when it matters") with a direct link to the Tier 1 manual page | `PP2.1`, `PP6.2`, coordinates with `R36.7` |
| One-line "Why this default?" cues | Compact domain-grounded rationale beside consequential defaults (e.g., Welch's test, Greenhouse–Geisser, REML, individual points + 95 % CI) explaining the design reason without lecturing | `PP1.1`, `PP1.3`, `SP4.1` |

### Wave 2: Plain-language result reading & vocabulary alignment

| Candidate feature | Scientists get | Provisional IDs |
|---|---|---|
| Collapsed-by-default "How to read this result" | Optional 2–3 sentence plain-language summary generated from the active result's exact units, groups, sample sizes, estimate, and CI — teaching accurate interpretation while avoiding binary significance verdicts | `PP3.1`, `PP3.2`, `SP1.5` |
| Single-vocabulary audit across UI, results, methods & manual | Verified terminology parity across modals, hover cards, Results sheets, Methods text, and Tier 1 manual pages (including localized catalogs) | `PP6.1`, `PP6.2` |

### Wave 3: Curated single-concept example projects

| Candidate feature | Scientists get | Provisional IDs |
|---|---|---|
| Sandbox teaching examples in Welcome Hub / Help | 5–6 tiny, realistic example projects — each illustrating one concept (*Pairing vs. unpaired*, *Pseudoreplication in nested data*, *Why extrapolation is fragile*, *Outliers vs. log-normal skew*, *Blocked experiments*) — with concise `Info` sheet notes and zero clutter in normal workspaces | `PP5.1`, `PP5.2` |

### Wave 4: Smooth GUI-to-template & automation ramp

| Candidate feature | Scientists get | Provisional IDs |
|---|---|---|
| Transparent workflow-to-automation bridge | Easy discovery of reusable templates and equivalent CLI/automation commands from familiar GUI actions, using the exact same domain terms rather than a second vocabulary | `PP4.1`–`PP4.3`, `PP6.1` |

---

## Explicit non-goals (out of scope)

| Excluded pattern | Why excluded |
|---|---|
| First-run onboarding tours or coach-mark overlays | Interrupts scientists who arrive with real data; violates `PP2.2` and `DP4.2`. |
| "Beginner Mode" / "Simple Mode" toggles | Creates a relearning wall and hides real capabilities; violates `PP2.3`, `DP2.4`, and §2.1. |
| "Did you know?" tip popups or gamified progress badges | Adds visual noise and patronizing tone; violates `PP2.2` and `DP2.5`. |
| Data-driven "try another test" recommendations | Encourages *p*-hacking and undermines plan-based statistical thinking; violates `PP3.3` and `SP3.2`–`SP3.4`. |
