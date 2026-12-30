# CurveBook Feature Specifications

Tracked, clean-room product specifications for **CurveBook**. These documents define CurveBook's committed capabilities (**Before 1.0** / `Pre-1.0` and **After 1.0** / `1.x`), explicit product boundaries, and backlog triage in neutral scientific and user-workflow terms.

> [!IMPORTANT]
> **No Time-Horizon Estimates (Binary `Before 1.0` vs. `After 1.0` Only).** These specifications classify committed capabilities strictly on a binary release boundary: **Before 1.0** (`Pre-1.0`) or **After 1.0** (`1.x`). They never estimate calendar time, effort, or release velocity — whether **Before 1.0** takes a week or many months is solely a maintainer decision and never determines whether a capability belongs before or after `1.0`.
>
> **Delivery Roles:**
> - **Before 1.0 (`Pre-1.0`)** splits into **`Release Blocker`** (active scientific-correctness bugs, `SP*`/`VP*` `MUST` closures, missing primary uncertainty, data-loss/crash prevention, non-coercion guarantees, and curated everyday workflow blockers that must not ship broken in `v1.0.0`) and **`Foundation`** (schema contracts, statistical/visual default locks, shared dialog/parser plumbing, and forward-compatibility hooks that must settle before the `1.0` freeze so saved projects never shift silently).
> - **After 1.0 (`1.x`)** consists of **`Enhancement`** (additive capabilities, reporting depth, figure polish, `R24.2`-deferred features, and `1.x` extensibility tracks shipped without breaking the frozen `1.0` schema or default contract).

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

## 3. Six-Way Decision Taxonomy & Binary Release Boundaries

Capability triage decouples **where and how a capability belongs** (the 6-way verdict) from **which side of the `1.0` stability freeze it belongs on** (the binary release boundary). Every committed capability is classified strictly as **Before 1.0** (`Pre-1.0`) or **After 1.0** (`1.x`) based solely on scientific correctness, schema/defaults freeze criteria ([`ROADMAP.md` `R14.9`](../ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)), and `R24.2` readiness — never calendar estimates.

### Decision Verdicts (6-Way)

| Verdict | Meaning & Surface Placement |
|---|---|
| **`Core`** | Essential everyday scientific, workflow, or figure capability surfaced directly on primary desktop workflows and controls. |
| **`Advanced`** | Specialist capability surfaced cleanly through bounded progressive disclosure (`Advanced` sections, specialist model/test pickers, or secondary tabs) with modified-state scent (`DP2.4`, `I5.6`, `I5.8`). |
| **`Headless`** | Engine, `curvebook-cli`, MCP, or `.pzfx`/`.prism` interoperability capability deliberately kept off desktop chrome to preserve UI restraint (committed in [`02`](02-everyday-desktop-workflows.md), preserved via architectural seams in [`04`](04-1x-compatibility-and-extensibility.md#22-headless-only-preservation-matrix), and tracked in [`boundaries-and-non-goals.md` §4.1](boundaries-and-non-goals.md#41-headless-only-engine-cli-mcp--interop-seams)). |
| **`Consolidate`** | Overlapping setting, redundant dialog, or scattered micro-control absorbed into a single existing surface, Inspector section, figure style, or analysis dialog (governed in [`04`](04-1x-compatibility-and-extensibility.md) and [`boundaries-and-non-goals.md` §4.2](boundaries-and-non-goals.md#42-consolidated-absorbed-into-unified-surfaces)). |
| **`Demand-gated`** | Valid, scientifically sound capability outside current **Before 1.0** and **After 1.0** commitments; parked in `Backlog` until real user demand passes the 9-question U13 admission test ([`boundaries-and-non-goals.md` §4.3](boundaries-and-non-goals.md#43-demand-gated-parked-until-demand-clears-u13), including multi-project in-window document tabs). |
| **`Reject`** | Explicitly declined across three distinct categories (`scientific-integrity`, `security-cleanroom`, and `product-identity`) with no release assignment (`-`) in [`boundaries-and-non-goals.md` §1–§3](boundaries-and-non-goals.md#1-scientific-integrity-non-goals). |

### Binary Release Boundaries & Delivery Roles (Decoupled from Verdict)

| Release Boundary | Delivery Roles | Single-Sourced Scope | Stability Contract |
|---|---|---:|---|
| **Proposed `Before 1.0` Candidates (`Pre-1.0`)** | `Release Blocker` (`30`) · `Foundation` (`26`) | **56** spec requirements | Proposed candidates before the `1.0` schema and defaults freeze (`R14.9`): freeze-critical scientific correctness closures (`31`: `14` Blockers, `17` Foundations), everyday desktop workflow essentials (`14`: `9` Blockers, `5` Foundations), and publication-figure honesty fundamentals (`11`: `7` Blockers, `4` Foundations). *(This PR defines clean-room prospective specifications only without editing `docs/ROADMAP.md`; adopting proposed `Before 1.0` items into `R14.9` and reconciling `R34.6`, `R34.7`, `R24.1`, and `R24.2` happens in a dedicated follow-up `ROADMAP.md` PR.)* |
| **After 1.0 (`1.x`)** | `Enhancement` (`184`) | **184** spec requirements | Committed post-`1.0` additive releases (`67` in `01`, `59` in `02`, `33` in `03`, `25` in `04`: `CE-B01`–`CE-B25`), delivered without breaking the `1.x` `.curvebook` file-format or saved-default stability contract ([`ROADMAP.md` `R14.9`](../ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)). |
| **Backlog** | Unscheduled | Themes only | Unscheduled `Headless`, `Consolidate`, and `Demand-gated` capability themes documented in [`boundaries-and-non-goals.md` §4](boundaries-and-non-goals.md#4-headless-only-consolidated--demand-gated-backlog). |
| **Reject (`-`)** | Declined | Explicit boundaries | Permanently declined with documented rationale and clean-room alternatives in [`boundaries-and-non-goals.md` §1–§3](boundaries-and-non-goals.md#1-scientific-integrity-non-goals). |

Decoupling verdict from release boundary keeps architectural placement honest: a capability can be committed **Before 1.0** or **After 1.0** as `Headless` (for example, CLI batch extraction or format round-trip fidelity) or `Consolidate` (for example, merging overlapping options into one Inspector control) without forcing new desktop chrome.

---

## 4. Specification Index

Every requirement has **exactly one canonical owner** across `01`–`04` (zero cross-spec duplication); secondary specs cross-link to the owning ID rather than restating requirements. Counts below reflect exact 1:1 auditable requirements specified in `01`–`04`. **Proposed `Before 1.0` Candidates** represent clean-room prospective specifications only (this PR does not edit [`docs/ROADMAP.md`](../ROADMAP.md)); adopting proposed items into `R14.9` and reconciling `R34.6`, `R34.7`, `R24.1`, and `R24.2` happens in a dedicated follow-up `ROADMAP.md` PR.

| Specification | Focus | Proposed `Before 1.0` Candidates (`Pre-1.0`) | After 1.0 (`1.x`) | Total |
|---|---|---:|---:|---:|
| [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) | Statistical tests, curve fitting, uncertainty reporting, diagnostics, exclusions, and methods provenance (`SC-A*`, `SC-B*`) | **31** *(14 Blockers, 17 Foundations)* | **67** | **98** |
| [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md) | Tables, data entry, transforms, project navigation, analysis setup, and everyday editing flows (`EW-A01`–`EW-A14`, `EW-B01`–`EW-B59`) | **14** *(9 Blockers, 5 Foundations)* | **59** | **73** |
| [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) | Graph types, honest visual encodings, axes, annotations, multi-panel layouts, and publication export (`FIG-A1`–`FIG-A11`, `FIG-B1`–`FIG-B33`) | **11** *(7 Blockers, 4 Foundations)* | **33** | **44** |
| [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md) | `1.0` freeze contract, `.pzfx`/`.prism` & `.xlsx` interop, templates, typed dates, headless-first boundary, and `1.x` extensibility (`CE-B01`–`CE-B25`) | **0** | **25** | **25** |
| **Total Single-Sourced Requirements** | **All four implementation specifications (zero cross-spec duplication)** | **56** *(30 Release Blockers, 26 Foundations)* | **184** | **240** |
| [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) | Scientific integrity non-goals, security/privacy/clean-room boundaries, product-identity boundaries, and unscheduled `Headless` / `Consolidate` / `Demand-gated` backlog themes | — | — | *(Boundaries & Backlog)* |

### How `docs/specs/` Relates to `docs/implementation/` and `docs/ROADMAP.md`

- **`docs/specs/`** holds **prospective** design specifications and explicit product boundaries for committed `Before 1.0` and `After 1.0` capabilities (plus non-goals and backlog graduation rules).
- **`docs/implementation/`** holds the living **as-built** architecture and implementation reference for shipped code — once a capability from `docs/specs/` lands, its durable behavior moves into `docs/implementation/` and [`docs/STATUS.md`](../STATUS.md).
- **`docs/ROADMAP.md`** holds the active **claimable PR queue** (`R<m>.<n>`), tracking branch claims, execution order, and release-gate completion.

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
