# Feature Scope: Turning CurveBook's Statistical Philosophy into Software

> **Product scope.** What CurveBook will do for scientists so the shipped product matches [`statistical-philosophy.md`](statistical-philosophy.md), grouped into waves. The requirements live in the `SP*` rules. Claimable work, crate touchpoints, and verification live in the [`R33` track of `ROADMAP.md`](ROADMAP.md#statistical-philosophy-implementation-r33), one item per pull request.

CurveBook already ships much of the foundation: numeric *P* values, opt-in significance stars, profile-likelihood CIs with open bounds, `Ambiguous` fit flags, REML with Kenward–Roger df on nested models (`SP3.7`), per-cell exclusion notes, global curve fitting, opt-in Kaplan–Meier RMST, prospective-only power tools, nested-graph unit summaries (`R24.8`), individual trajectories for XY replicates and paired data (`SP2.4`), and log-scale ratio methods (`SPD16`). This scope covers what changes or is added, without inflating the interface (`SP10`, [`interface-design.md`](interface-design.md) `U1`–`U12`).

```mermaid
flowchart LR
    W1["Wave 1: Honesty & missing CIs"]
    W2["Wave 2: New defaults"]
    W3["Wave 3: Design provenance"]
    W4["Wave 4: Curve fitting (parked)"]
    W5["Wave 5: Fast-follow"]

    W1 --> W2 --> W3 --> W5
    W1 --> W4
```

---

## Guardrails

- **Where each disclosure lives (`SP10`):** the result sheet carries only actionable, one-sentence, dismissible notes; routine caveats go in the details drawer (`Assumptions` tab); full provenance goes in the methods report.
- **Saved projects never shift (`SP4.3`, `SP8.1`, decision 15):** saved files already store the analysis method, multiplicity correction, and error-bar metric explicitly, so a new default reaches only new analyses and graphs. Headless calls that omit a parameter are the remaining path for a silent shift; `R33.9` settles that before any default changes.
- **One schema bump per release:** the first Wave 2 or 3 item that persists a new field or enum variant raises the document schema to v13 so older releases refuse those files cleanly ([`file-formats.md`](file-formats.md)); later items in the same release extend that migration.

## Open calls

1. **Headless defaults (`R33.9`):** whether CLI, MCP, and batch calls that omit a parameter follow new defaults (with release notes) or keep the old ones.
2. **Meaning of `Pass` (`R33.1`):** keep `Pass` for explicit criteria (variance inflation, Cook's distance, expected cell counts, minimum *n*), or retire it for `Info` everywhere.
3. **Welch ANOVA (`R33.10`):** a new `WelchAnova` method, or show only the Welch row of `BrownForsytheAndWelch`.
4. **Wave 4, robust-fit uncertainty (`SPD10`):** analytic sandwich covariance (Ritz et al., 2015) or design-matched residual bootstrap (Hesterberg, 2015).
5. **Wave 4, provisional clauses:** verify the textbook-summary parts of `SP6.5`/`SP6.6` against printed text before anything enforces them.

---

## Features by wave

### Wave 1: Honesty, wording, and missing CIs (no schema change)

Stored numbers and executed methods never change; newly computed sheets gain the additions.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Diagnostics-only assumption checks | Every statistical check reports non-rejection as information. Student's *t* reports variance concerns as a warning and keeps the selected analysis. | `SPD3` (statistical analyses), `SPD5` (resolved) | `R33.1` |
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
| Default-change guard | Proof that older projects reopen and rerun unchanged; a stated rule for scripts | `SP4.3`, `SP8.1` | `R33.9` |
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

### Wave 4: Curve fitting and dose–response (parked until curve fitting unpins)

Listed under **Parked** in [`ROADMAP.md`](ROADMAP.md#parked).

| Feature | Users get | IDs |
|---|---|---|
| ROUT all-points comparison | The all-points fit one click away; the filtered fit labelled post-selection | `SPD4` |
| Robust-fit uncertainty | Parameter SEs and CIs in pure robust mode (method per open call 4) | `SPD10` |
| Dose–response guardrails | Exact dose 0, Sebaugh bend-point check, relative vs. absolute EC50, *R*² paired with residual diagnostics | `SP6.1`–`SP6.7` |
| Fit diagnostics and wording | Neutral status for non-rejecting fit diagnostics. AICc wording and display-only labelling for linearising transforms follow verification of the provisional clauses. | `SPD3` (curve fitting), `SP6.5`, `SP6.6`, `SP7.3` |
| Curve parameter contrasts and two-stage curves | Desktop controls for ΔlogEC50 contrasts (`R26.19`); one fit per experiment with a screening view (`R26.17`) | `R26.16`, `R26.17` |

### Wave 5: Fast-follow

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| One-click sensitivity comparison | Side-by-side with/without exclusions, parametric vs. rank-based, or fit weightings | `SP5.4` | `R26.12` |
| Design analysis in Power Studio | Power, Type S error, and exaggeration for an external effect under one stated model (headless done) | `SP11.1` | `R26.19` |

---

## Out of initial scope (deferred backlog)

Parked so the waves above stay shippable; any item can be pulled forward later. The source of each is in the sources file's [*Ideas reported*](statistical-philosophy-sources.md#ideas-reported) table.

| Category | Deferred |
|---|---|
| Robust & nonparametric methods | Common-language effect size; Hedges' *g*<sub>av</sub> / Glass's Δ (trimmed means, Yuen's test, robust spread, and shift function are headless in `R26.13`–`R26.14`, desktop wiring in `R26.19`) |
| Pharmacology & clinical workflows | GPCR ligand bias (`R26.18`); native nondetects (`SPA27`); per-subject summary-measure extractor; E-value for relative risk; Model II regression; transform-both-sides and benchmark dose |
| Graphs | SuperPlot preset; estimation plot as suggested graph; equivalence plot; compatibility curves; cumulative-event survival plots and tail curtailment; contingency probability plots |
| Reporting & planning | ARRIVE 2.0 checklist and imported randomisation/power records; nested-design power planning; dose-grid assessment across plausible curve shapes; proportion credible interval; JZS large-*n* coverage |
| Public website | Publishing [`drafts/statistical-philosophy/statement.md`](drafts/statistical-philosophy/statement.md) |

## Verification

Each item is checked four ways, as its roadmap entry specifies: independent numerical oracles (`D1`), reopen-vs-rerun fixtures (`R33.9`), human-path GUI workflows with accessibility inspection, and behavioural output tests (static text scans only inside existing `cargo xtask` gates, per [`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
