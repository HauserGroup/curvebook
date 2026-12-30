# CurveBook Feature Specifications

Tracked, clean-room product specifications for **CurveBook**. These documents define CurveBook's committed capabilities (`Pre-1.0` and `1.x`), explicit product boundaries, and backlog triage in neutral scientific and user-workflow terms.

Every specification in this directory is anchored to CurveBook's adopted philosophies — [Statistical Philosophy](../statistical-philosophy.md) (`SP1`–`SP11`), [Visualisation Philosophy](../visualisation-philosophy.md) (`VP1`–`VP8`), [Figure Design](../figure-design.md) (`F1`–`F6`), [Design Philosophy](../design-philosophy.md) (`DP1`–`DP7`), [Interface & Usability Design](../interface-design.md) (`I1`–`I9`, `U1`–`U13`), and [`AGENTS.md` §1](../../AGENTS.md#1-hard-rules-must) — so contributors and fresh agent sessions can implement features directly without consulting any external product material.

---

## 1. CurveBook's Five Competitive Pillars

Every committed capability serves at least one of CurveBook's five pillars:

1. **Scientific correctness** — Honest, transparent defaults (`SP1`–`SP11`), estimation-first reporting with uncertainty and *n* leading numeric *P* values, cited and oracle-verified `D1` numerical routines, explicit handling of exclusions and missingness, and zero silent method switching or pretest gating.
2. **Effortless everyday analysis** — Short, predictable bench workflows (`DP1`–`DP7`, `U1`–`U13`), direct manipulation paired with non-modal symbolic precision, immediate Undo instead of habitual modal confirmations, bilingual command search, and staged specialist depth that never slows routine work.
3. **Exceptional scientific figures** — Publication-ready figures on first creation (`VP1`–`VP8`, `F1`–`F6`), individual observations shown before summaries, deterministic beeswarm placement, honest scales and uncertainty bands, perceptually uniform CVD-safe palettes, crisp vector/raster export, and clean handoff via editable SVG/PDF to a dedicated vector illustration editor when bespoke artwork is needed.
4. **Reproducibility** — Every result is an inspectable record (`SP8`), executed methods, assumptions, exclusions, and seeds are captured in generated methods reports and figure captions (`VP8.4`, `SP8.7`), and a headless-first `curvebook-engine` guarantees identical execution across the desktop GUI, `curvebook-cli`, batch manifests, and MCP.
5. **Interoperability & ownership** — Open, versioned `.curvebook` project files with forward migrations (`docs/file-formats.md`), clean-room import and export for `.pzfx files` and `.prism files` alongside CSV/TSV/XLSX/JSON/SVG/PDF/OOXML, zero-telemetry pure-Rust binaries (`AGENTS.md` §1), and permissive `MIT OR Apache-2.0` licensing so scientists permanently own their data and workflows.

---

## 2. The U13 / DP2.5 Admission Test

CurveBook grows capability without growing complexity ([`DP2.5`](../design-philosophy.md#dp25-grow-capability-without-growing-complexity), [`U13`](../interface-design.md#114-complexity-review-u13)).

> **Binding rule:** Progressive disclosure is not a universal justification for adding features — hidden complexity is still complexity.

Before admitting any new capability into a committed specification (or promoting a demand-gated backlog item), evaluate it against the **9-question U13 / DP2.5 admission test**:

| # | Question | What must be answered |
|---:|---|---|
| 1 | **Necessity** | What scientific or workflow problem does this solve, and what goes wrong if CurveBook leaves it out? |
| 2 | **Visibility** | Who needs to see it, when, and how often? What justifies a permanent place on screen? |
| 3 | **Defaults** | Can a defensible default remove a decision? Which study-design facts must the scientist supply? |
| 4 | **Integration** | Can an existing command, dialog group, or workflow absorb the capability cleanly? |
| 5 | **Impact** | What extra scanning, decisions, or interruptions face a scientist who never uses it? |
| 6 | **Simplification** | Which overlapping controls, steps, or legacy choices can be consolidated or retired? |
| 7 | **Discoverability** | How does a first-time user find it, and how does a returning user recognise non-default settings in a collapsed group, inactive tab, or reopened sheet? |
| 8 | **Familiarity** | Is the capability placed where returning CurveBook users and bench scientists look first without breaking learned locations (`DP2.2`)? |
| 9 | **Scientific integrity** | Can the scientist still see consequential assumptions, exclusions, warnings, constraints, and non-default settings in time to act and reconstruct how the result was produced? |

When a proposed addition also alters an existing surface, command sequence, or label, apply the two companion change-evaluation checks in [`interface-design.md` §11.4](../interface-design.md#114-complexity-review-u13): **Transfer** (which existing terms, action sequences, and shortcuts remain intact) and **Disruption** (what concrete scientific, accessibility, efficiency, or comprehension gain justifies any relearning).

---

## 3. Six-Way Decision Taxonomy & Release Horizons

Capability triage decouples **where and how a capability belongs** (the 6-way verdict) from **when it ships** (the release horizon). Across **1,152** evaluated unique capabilities spanning 28 functional areas:

### Decision Verdicts (6-Way)

| Verdict | Unique Count | Meaning |
|---|---:|---|
| **`Core`** | 250 | Essential everyday scientific, workflow, or figure capability surfaced directly on primary desktop workflows and controls. |
| **`Advanced`** | 51 | Specialist capability surfaced cleanly through bounded progressive disclosure (`Advanced` sections, specialist model/test pickers, or secondary tabs) with modified-state scent (`DP2.4`, `I5.6`, `I5.8`). |
| **`Headless`** | 115 | Engine, `curvebook-cli`, MCP, or `.pzfx`/`.prism` interoperability capability deliberately kept off desktop chrome to preserve UI restraint (`3` committed in `Pre-1.0`, `112` in `Backlog`). |
| **`Consolidate`** | 147 | Overlapping setting, redundant dialog, or scattered micro-control absorbed into a single existing surface, Inspector section, figure style, or analysis dialog (`14` committed in `Pre-1.0`/`1.x`, `133` in `Backlog`). |
| **`Demand-gated`** | 378 | Valid, scientifically sound capability outside current release commitments; parked in `Backlog` until real user demand justifies passing the U13 admission test. |
| **`Reject`** | 211 | Explicitly declined across three distinct categories — `scientific-integrity` (`55`), `security-cleanroom` (`5`), and `product-identity` (`151`) — with no release horizon (`-`). |

### Release Horizons (Decoupled from Verdict)

| Horizon | Unique Count | Scope & Stability Contract |
|---|---:|---|
| **`Pre-1.0`** | 87 | Committed before `v1.0.0`: scientific correctness gaps, core everyday desktop workflows, and essential figure fundamentals. |
| **`1.x`** | 231 | Committed post-`1.0` minor releases, delivered without breaking the `1.x` `.curvebook` file-format or saved-default stability contract ([`ROADMAP.md` `R14.9`](../ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)). |
| **`Backlog`** | 623 | Unscheduled `Headless` (`112`), `Consolidate` (`133`), and `Demand-gated` (`378`) capabilities. |
| **`Reject (-)`** | 211 | Declined with documented rationale and alternatives in [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md). |

Decoupling verdict from horizon keeps architectural placement honest: a capability can be committed for `Pre-1.0` or `1.x` as `Headless` (for example, CLI batch extraction or format round-trip fidelity) or `Consolidate` (for example, merging overlapping options into one Inspector control) without forcing new desktop chrome.

---

## 4. Specification Index

| Specification | Focus | `Pre-1.0` | Committed `1.x` | Total Committed |
|---|---|---:|---:|---:|
| [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) | Statistical tests, curve fitting, uncertainty reporting, diagnostics, exclusions, and methods provenance | 50 | 65 | 115 |
| [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md) | Tables, data entry, transforms, project navigation, analysis setup, and everyday editing flows | 25 | 53 | 78 |
| [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) | Graph types, honest visual encodings, axes, annotations, multi-panel layouts, and publication export | 12 | 87 | 99 |
| [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md) | `.pzfx`/`.prism` interoperability, automation, CLI/MCP extensibility, and post-`1.0` platform integrations | 0 | 26 | 26 |
| **Total Committed Scope** | **All four implementation specifications** | **87** | **231** | **318** |
| [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) | Scientific integrity non-goals (`55`), security/clean-room boundaries (`5`), product-identity boundaries (`151`), and backlog themes (`623`) | — | — | *(834 boundary & backlog items)* |

---

## 5. Guide for Contributors & Fresh Agent Sessions

These specifications are written to be self-contained, neutral engineering inputs:

1. **Claim before branching:** Locate or create the corresponding `R<m>.<n>` item in [`../ROADMAP.md`](../ROADMAP.md), claim it with date and branch name, and work in an isolated worktree (one item per pull request).
2. **Respect boundaries before designing:** Check [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) first so you do not re-introduce a scientific-integrity violation, security breach, or product-identity expansion while implementing a related capability.
3. **Extend through canonical seams (headless-first):** Route every document, data, analysis, and graph mutation through `curvebook-engine` (`Session::execute`) and register commands, analyses, equations, and UI actions only through the declarative seams in [`../extending.md`](../extending.md). Never mutate `Project` directly from UI layers.
4. **Preserve file-format stability:** Follow [`../file-formats.md`](../file-formats.md) for versioned `.curvebook` schema migrations, forward-version refusal, and clean-room `.pzfx files` / `.prism files` compatibility. Never silently alter saved analysis results across versions (`SP4.3`).
5. **Stay strictly clean-room:** Implement exclusively from these neutral requirements, peer-reviewed literature, and CurveBook's own design specs ([`../clean-room.md`](../clean-room.md)). Never copy vendor prose, visual chrome, or copyleft code.
6. **Verify thoroughly:**
   - Numerical and statistical work (`D1`): cite a peer-reviewed source or NIST StRD spec, test degenerate edge cases (`NaN`, `±Inf`, empty, zero variance, singular matrices), and validate against an independent verified oracle.
   - Desktop UI work: verify via five-stage human-path `WorkflowRun` tests, inspect AccessKit output (`ui_inspect` / `ui.inspect`) alongside screenshots ([`../interface-design.md` §9.1](../interface-design.md#91-known-accessibility-failure-modes)), and confirm the U13 complexity review in the PR template.
   - Repository gates: pass `cargo xtask ci quick` (including `brands`, `cleanroom`, `layers`, and generated command/schema `--check` gates) with zero warnings.
