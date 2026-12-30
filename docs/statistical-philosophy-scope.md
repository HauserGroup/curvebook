# Feature Scope: Turning CurveBook's Statistical Philosophy into Software

> **Product scope.** What CurveBook will do for scientists so the shipped product matches [`statistical-philosophy.md`](statistical-philosophy.md), grouped into waves. The requirements live in the `SP*` rules. Claimable work, crate touchpoints, and verification live in the [`R33` track of `ROADMAP.md`](ROADMAP.md#statistical-philosophy-implementation-r33), one item per pull request.

CurveBook already ships much of the foundation: numeric *P* values, opt-in significance stars, profile-likelihood CIs with open bounds, `Ambiguous` fit flags, REML with Kenward–Roger df on nested models (`SP3.7`), per-cell exclusion notes, global curve fitting, opt-in Kaplan–Meier RMST, prospective-only power tools, nested-graph unit summaries (`R24.8`), individual trajectories for XY replicates and paired data (`SP2.4`), and log-scale ratio methods (`SPD16`). This scope covers what changes or is added, without inflating the interface (`SP10`, [`interface-design.md`](interface-design.md) `U1`–`U13`).

```mermaid
flowchart LR
    W1["Wave 1: Honesty & missing CIs (landed)"]
    W2["Wave 2: New defaults"]
    W3["Wave 3: Design provenance"]
    W4["Wave 4: Curve fitting (R33.20–R33.21 done; SPD4/SPD10 parked)"]
    W5["Wave 5: Fast-follow"]

    W1 --> W2 --> W3 --> W5
    W1 --> W4
```

---

## Guardrails

- **Where each disclosure lives (`SP10`):** the result sheet carries only actionable, one-sentence, dismissible notes; routine caveats go in the details drawer (`Assumptions` tab); full provenance goes in the methods report.
- **Saved projects never shift (`SP4.3`, `SP8.1`, decisions 15–16):** saved files already store the analysis method, multiplicity correction, and error-bar metric explicitly, so a new default reaches only new analyses and graphs. CLI, MCP, and batch calls that omit those parameters follow the new defaults (one source of truth with the GUI), accompanied by release notes, regenerated [`commands.md`](commands.md), and explicit echoing of the resolved settings; `R33.9` (landed) pins both guarantees before any default changes.
- **One schema bump per release:** the first Wave 2 or 3 item that persists a new field or enum variant raises the document schema to v13 so older releases refuse those files cleanly ([`file-formats.md`](file-formats.md)); later items in the same release extend that migration.

## Open calls

1. **Wave 4, robust-fit uncertainty (`SPD10`, parked):** analytic sandwich covariance (Ritz et al., 2015) or design-matched residual bootstrap (Hesterberg, 2015) — or amending `SP6.8` if neither gives reliable coverage at small bench *n*; settle with a small-sample 4PL coverage/runtime benchmark before unparking `SPD10`.

---

## Features by wave

### Wave 1: Honesty, wording, and missing CIs (no schema change — landed)

Landed (`R33.1`–`R33.8`, plus the `R33.9` default-change guard in Wave 2). Stored numbers and executed methods did not change; newly computed sheets gain the additions below.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Diagnostics-only assumption checks | Every statistical check reports non-rejection as information. Student's *t* reports variance concerns as a warning and keeps the selected analysis. | `SPD3` (resolved across stats & fit checklists), `SPD5` (resolved) | `R33.1` |
| Effect-size reporting | Validated uncertainty for effect sizes presented for inference. Effect-size labels identify the standardiser. | `SPD7`, `SP1.1`, `SP1.3`, `SP1.4` | `R33.2` |
| Self-explaining letters and power | Caption and methods sentence naming test and α for letter displays; "Power at *n* = 24" instead of "Achieved power", plus a planning-only note | `SPD6`, `SPD8` | `R33.3` |
| Uncheckable assumptions and small *n* | A details-drawer and methods-report block (independence, sampling, replicate level, survival follow-up); one note at *n* ≤ 5 | `SPD2`, `SP7.5` | `R33.4` |
| Unreachable significance | A factual note when an exact test cannot reach α at its sample size | `SP7.5` | `R33.5` |
| Fixed parameters vs. bounds | Fit summaries report fixed parameters separately from constrained ones | `SP6.2` | `R33.6` |
| Unit-count line | "*n* = 4 mice; points are wells; bars show 95 % CI of unit means" | `SPD18`, `SP2.3` | `R33.7` |
| Quietness pass | Result-sheet notes trimmed to one plain, dismissible sentence; re-audited after Wave 3 | `SP10` | `R33.8` |

### Wave 2: New defaults (new analyses and graphs only)

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Default-change guard *(landed)* | Proof that older projects reopen and rerun unchanged; scripts omitting parameters follow the new defaults | `SP4.3`, `SP8.1` | `R33.9` |
| Welch-first unpaired comparisons | Welch's *t* and a single Welch ANOVA by default; equal-variance tests one choice away; fold-change methods suggested for positive multiplicative data | `SPD14`, `SPD16` | `R33.10` |
| Family-wise follow-up defaults | The question and variance model determine the correction. Reports show the full family and identify interval coverage. | `SPD15`, `SPD17`, `SP8.6` | `R33.11` |
| Points + 95 % CI graphs | New group graphs show points with a 95 % CI; no bar at *n* ≤ 3 | `SPD13` | `R33.12` |
| Explicit equivalence bounds and survival measures | No ±0.5 prefill; optional "Why these bounds?" carried into reports. Median survival with CI beside the hazard ratio; RMST needs a user-set horizon. | `SPD9`, `SP1.7`, `SP3.2` | `R33.13` |
| SE-driven rounding | Displayed digits follow each estimate's uncertainty; `I6.10` updated to the adaptive *P* schedule | `SPD1` | `R33.14` |

### Wave 3: Design provenance and unit integrity

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Optional study fields | Scientists can name the unit, estimand, and study intent. Reports always explain what counted towards *n*. | `SPD11`, `SP8.5` | `R33.15` |
| Pre-specified ROC cutpoint | A user-entered threshold with its accuracy measures; data-chosen cutoffs labelled exploratory | `SPD12` | `R33.16` |
| Exclusions and normalisation | Per-group exclusion reasons; one quiet note on one-sample tests of control-normalised data | `SP5.1`–`SP5.3`, `SPA18` | `R33.17` |
| Independent-run workflow | Run-blocked summaries with each run's contrast beside the pooled estimate; singular mixed fits flagged | `SP3.6`, `SP3.7` | `R33.18` |
| Stated nulls, assumptions, and reasons | Each test's null and assumptions in the details drawer; "Why this default?" with a reviewer-ready sentence | `SP8.3`, `SP4.1`, `SP10.4` | `R33.19` |

### Wave 4: Curve fitting and dose–response

Already-landed pieces are marked done below; active Wave 4 work is tracked under [`ROADMAP.md` (`R33`)](ROADMAP.md#statistical-philosophy-implementation-r33), while `SPD4` and `SPD10` remain explicitly under [**Parked**](ROADMAP.md#parked).

| Feature | Users get | IDs | Roadmap / Status |
|---|---|---|---|
| Fit diagnostics, AICc & linearising transforms *(landed)* | Neutral `Info` status on all non-rejecting fit diagnostics (zero `Pass` items); non-hypothesis-testing AICc wording (`#389`); *R*² paired with *s*<sub>*y·x*</sub> and residual diagnostics; display-only warnings on all linearising transforms (`#389`) | `SPD3` (resolved), `SP6.5`, `SP6.6`, `SP7.3` | Done (`#389`, `crates/fit`) |
| Curve parameter contrasts *(landed)* | Desktop controls for ΔlogEC50 / parameter contrasts (`R26.16` headless + `R26.19` desktop GUI) | `SP6.4`, `R26.16` | Done (`R26.19`, `#641`) |
| Exact dose 0 in solver *(landed)* | Linear-X 4PL/5PL models (`agonist_vs_response_4pl`, `agonist_vs_response_5pl`) keep dose `0` at exact `0` during estimation | `SP6.7`, `SPA21` | Done (`crates/fit`) |
| Dose–response guardrails & fit wording *(landed)* | Sebaugh (2011) bend-point plateau check (relative 4PL with fixed/shared-global/local asymptote handling + predicted-response `absolute_ic50_4pl`), details-drawer + methods-report Relative vs. Absolute EC50/IC50 definitions, weighting-aware non-prescriptive homoscedasticity wording, and ROUT post-selection SE/CI caveat | `SP6.2`, `SP6.3`, `SPA24`, `SP3.2`, `SP3.3`, `SP10.1` | `R33.20` (done, `#726`) |
| Exact dose 0 on broken `Log10` X axes *(landed)* | Curve-overlay log sampling/interpolation fix, explicit `AxisSegment::zero_dose_anchor` recalculated dynamically from live positive data with a single `"0"` tick, extended `non_positive_on_log_axis` warning, and Graph Inspector one-click toggle | `SP6.7`, `SPA21` | `R33.21` (done, `#727`) |
| ROUT all-points comparison *(parked)* | The all-points fit one click away alongside ROUT `Eliminate`; explicitly parked (not redirected to manual-exclusion `R26.12`) | `SPD4`, `SP5.4` | [Parked](ROADMAP.md#parked) |
| Robust-fit uncertainty *(parked)* | Parameter SEs and CIs in pure `RobustCauchy` mode (method per [Open Call 1](#open-calls): small-sample 4PL coverage/runtime benchmark vs. amending `SP6.8`) | `SPD10`, `SP6.8` | [Parked](ROADMAP.md#parked) |
| Two-stage independent-run curves *(deferred)* | One XY sheet per run outputting extracted per-run parameters via `ResultSheet::analyzable_data` into existing lognormal/ratio-paired/RM/run-blocked tests, with `ResultSheet` include/exclude screening and `SP3.2` post-selection labelling + unselected summary one choice away | `SP3.2`, `SP3.6`, `SP6.1` | [`R26.17`](ROADMAP.md#r2617-two-stage-comparison-of-independent-experiment-curves) (deferred) |

### Wave 5: Fast-follow

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Exclusion sensitivity comparison | Side-by-side with vs. without manual exclusions (holding model and estimand fixed), plus factual exclusion-sensitivity prose in Methods Reports | `SP5.4` | `R26.12` |
| Design analysis in Power Studio *(landed)* | Power, Type S error, and exaggeration for an external effect under one stated model (headless + desktop GUI + companion graph) | `SP11.1` | `R26.19` (done, `#641`) |

---

## Out of initial scope (deferred backlog)

Parked so the waves above stay shippable; any item can be pulled forward later. The source of each is in the sources file's [*Ideas reported*](statistical-philosophy-sources.md#ideas-reported) table.

| Category | Deferred |
|---|---|
| Robust & nonparametric methods | Common-language effect size; Hedges' *g*<sub>av</sub> / Glass's Δ (trimmed means, Yuen's test, robust spread, and shift function shipped in `R26.13`–`R26.14` and desktop-wired in `R26.19`, `#641`) |
| Pharmacology & clinical workflows | GPCR ligand bias (`R26.18`); native nondetects (`SPA27`); per-subject summary-measure extractor; E-value for relative risk; Model II regression; transform-both-sides and benchmark dose |
| Graphs | SuperPlot preset; estimation plot as suggested graph; equivalence plot; compatibility curves; cumulative-event survival plots and tail curtailment; contingency probability plots |
| Reporting & planning | ARRIVE 2.0 checklist and imported randomisation/power records; user-chosen one-step alternative-model sensitivity view (Decision 4); nested-design power planning; dose-grid assessment across plausible curve shapes; proportion credible interval; JZS large-*n* coverage |
| Public website | Publishing [`drafts/statistical-philosophy/statement.md`](drafts/statistical-philosophy/statement.md) |

## Verification

Each item is checked four ways, as its roadmap entry specifies: independent numerical oracles (`D1`), reopen-vs-rerun fixtures (`R33.9`), human-path GUI workflows with accessibility inspection, and behavioural output tests (static text scans only inside existing `cargo xtask` gates, per [`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
