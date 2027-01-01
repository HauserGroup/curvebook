# CurveBook Pedagogy Philosophy (Learning the Tool, While Using It, and With It)

> **Draft scaffold — not yet adopted.** This document is an open, evidence-first starting point for CurveBook's fourth philosophy pillar. Following the same process as [Statistical Philosophy](statistical-philosophy.md), [Visualisation Philosophy](visualisation-philosophy.md), and [Design Philosophy](design-philosophy.md), concrete principles and strong positions will emerge from reading and triaging the literature in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md) — **sources first**, maximally opinionated where the science backs it, and genuinely open where it does not.

**Scope (tentative).** This document covers three related modes of learning around CurveBook:

1. **Learning *the* tool** — how scientists go from first launch to returning after weeks away to daily fluency (and on to reusable templates or scriptable workflows).
2. **Learning *while using* the tool** — how everyday research work in CurveBook can quietly build statistical and visual judgment without interrupting, lecturing, or adding friction (`DP2.5`).
3. **Learning *with* the tool** — how students, trainees, PIs, and courses can intentionally use CurveBook to explore statistical and data-analysis concepts hands-on.

It complements — and does not duplicate — [Statistical Philosophy](statistical-philosophy.md) (what is statistically sound), [Visualisation Philosophy](visualisation-philosophy.md) (what is visually honest), [Design Philosophy](design-philosophy.md) (how the interface behaves and feels), and [Documentation Design](documentation-design.md) (how published manuals and references are structured).

**MUST**, **SHOULD**, and **MAY** will follow RFC 2119 / RFC 8174 as in [`design-language.md`](design-language.md#how-to-read-this-spec) once positions are adopted. Source locators, triage rules, and the decision log live in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md). Implementation scope belongs in [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md) once positions are settled.

---

## 1. Shared framing

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions. *(Shared framing with [Design Philosophy](design-philosophy.md#1-the-philosophy), [Statistical Philosophy](statistical-philosophy.md#1-vision-and-audience), and [Visualisation Philosophy](visualisation-philosophy.md#1-the-philosophy).)*

CurveBook serves the experimental scientists described in [Statistical Philosophy §1.3](statistical-philosophy.md#13-who-we-are-designing-for) and [Design Philosophy §1.1](design-philosophy.md#11-the-scientists-work) — alongside students, trainees, and instructors who use CurveBook for lab onboarding or coursework.

### 1.1 Foundations

*Populated as sources are triaged in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md).*

- **Learner-centered growth and uneven expertise ([Soloway, Guzdial & Hay, 1994](pedagogy-philosophy-sources.md#soloway-guzdial--hay-1994)).** Professionals are learners whenever they step into an unfamiliar method, and expertise develops unevenly across tasks (*horizontal décalage*) — the same scientist may want zero support for dose–response curves and full explanation on their first survival analysis. Software scaffolding should therefore be task-local and permanently available on demand rather than tied to a global Beginner/Expert mode, and CurveBook rejects rigid "tight process control" gates for **all** users regardless of experience level.

---

## 2. Taking a position

Apply the shared decision test from [Design Philosophy §2](design-philosophy.md#2-taking-a-position-and-showing-our-work):

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** This is what the philosophy is for. | **Don't choose for them.** Show the options side by side, each labelled with what it assumes. |
| **Low consequence** | **Make it a rule** in the spec; no philosophy needed. | **Follow convention** and move on. |

---

## 3. Principles

*Intentionally empty until literature triage in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md) establishes the evidence base. Stable principle IDs (`PP1`, `PP2`, …) will be assigned only as positions are justified and adopted.*

---

## 4. Open questions for literature triage

Questions this philosophy aims to answer from empirical HCI, cognitive science, and statistics-education evidence:

1. **First run and returning:** What actually helps domain scientists succeed on first use and regain fluency after multi-week gaps without onboarding tours or reduced-functionality modes?
2. **Ambient learning vs. interruption:** What forms of in-workflow feedback, defaults, and visual encodings measurably improve statistical reasoning during real work without slowing down or annoying experts (`DP2.5`)?
3. **Pull-only explanation:** When scientists *do* ask what a term, assumption, or result means, what makes an explanation build an accurate mental model rather than noise or misplaced confidence?
4. **Opt-in study and teaching:** What separates genuinely effective hands-on examples and teaching datasets from passive demos — and how should Mode 3 (learning *with* the tool) stay cleanly separated from everyday research workspaces?
5. **Boundaries with sibling specs:** Which existing rules in `DP2.4`, `DP5`, `SP3`–`SP4`, and [`documentation-design.md`](documentation-design.md) stay where they are, and which belong here?

---

## 5. Where related rules live today

| Topic | Spec |
|---|---|
| Statistical defaults, assumptions, reporting, methods | [Statistical Philosophy](statistical-philosophy.md) |
| Graphs, figures, visual encodings, captions | [Visualisation Philosophy](visualisation-philosophy.md) and [Figure Design](figure-design.md) |
| UX chrome, discovery, `DP2.5` complexity review, `DP5` in-place help | [Design Philosophy](design-philosophy.md) and [Interface Design](interface-design.md) |
| Published manual tiers, tutorials (`T1`–`T11`), writing (`W1`–`W12`), page types (`P1`–`P12`) — concrete documentation spec under this philosophy | [Documentation Design](documentation-design.md) (and `R12.21` in [`ROADMAP.md`](ROADMAP.md) for `Examples ↔ Tutorials ↔ References` alignment) |
| Evidence ledger, triage protocol, candidate reading queue, decision log | [Pedagogy Philosophy: sources](pedagogy-philosophy-sources.md) |
| Post-`1.0.0` implementation scope (placeholder) | [Pedagogy Philosophy: scope](pedagogy-philosophy-scope.md) |
