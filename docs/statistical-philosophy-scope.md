# Feature Scope: Turning CurveBook's Statistical Philosophy into Software (draft)

> **Draft product scope.** What CurveBook will do for scientists so the shipped product matches [`statistical-philosophy.md`](statistical-philosophy.md). Not active roadmap policy until approved and placed into [`ROADMAP.md`](ROADMAP.md).
>
> **Ownership:** this file says *what* users get and in which wave. The requirements themselves live in the `SP*` rules; PR slices, crate paths, and tests live in [`statistical-philosophy-plan.md`](statistical-philosophy-plan.md) under the same wave names.

CurveBook already ships much of the foundation: exact *P* values, opt-in significance stars, profile-likelihood CIs with open bounds, `Ambiguous` fit flags, REML with Kenward–Roger df on nested models (`SP3.7`), per-cell exclusion notes, global curve fitting, opt-in Kaplan–Meier RMST, and prospective-only power tools. This scope covers what changes or is added, without inflating the interface (`SP10`, [`interface-design.md`](interface-design.md) `U1`–`U12`).

```mermaid
flowchart LR
    P0["Phase 0: Internal adoption"]
    W1["Wave 1: Honesty & missing CIs"]
    W2A["Wave 2a: Reproducibility guard"]
    W2B["Wave 2b: New defaults"]
    W3["Wave 3: Design provenance"]
    W4["Wave 4: Curve fitting (when unpinned)"]
    W5["Wave 5: Fast-follow"]

    P0 --> W1 --> W2A --> W2B --> W3 --> W5
    W1 --> W4
```

---

## Guardrails

- **Where each disclosure lives (`SP10`):** the result sheet carries only actionable, one-sentence, dismissible notes; routine caveats go in the details drawer (`Assumptions` tab); full provenance goes in the methods report.
- **Saved projects never shift (`SP4.3`, `SP8.1`, decision 15):** Wave 2a lands before any default changes in Wave 2b.

## Open calls

1. **Wave 4 — robust-fit uncertainty (`SPD10`):** analytic sandwich covariance (Ritz et al., 2015) or design-matched residual bootstrap (Hesterberg, 2015).
2. **Wave 4 — provisional clauses:** verify the textbook-summary parts of `SP6.5`/`SP6.6` against printed text before anything enforces them.
3. **Wave 5 — two power numbers (`R26.15`):** how the shifted central-*t* design analysis sits beside Power Studio's exact noncentral-*t* power at small *df*.

---

## Features by wave

### Phase 0 — Adoption & backlog

| Feature | Users get | IDs |
|---|---|---|
| Internal adoption | The statistical specification guides contributor work. The public statement stays in draft and the evidence ledger retains ideas for future triage. | — |

### Wave 1 — Honesty, wording & missing CIs (no schema change)

Stored numbers and executed methods never change; newly computed sheets gain the additions.

| Feature | Users get | IDs |
|---|---|---|
| Diagnostics-only assumption checks | Newly calculated statistical results report non-rejection as information. Student's *t* reports variance concerns as a warning and keeps the selected analysis. | `SPD3` (statistical analyses), `SPD5` (resolved) |
| Effect-size reporting | Validated uncertainty for primary estimates presented for inference. Effect-size labels identify the standardiser. | `SPD7`, `SP1.1`, `SP1.3`, `SP1.4` |
| Self-explaining letter displays | Caption and methods sentence naming test and α | `SPD6` |
| Uncheckable assumptions | A details-drawer and methods-report block (independence, sampling, replicate level, survival follow-up) | `SPD2` |
| Small-*n* and unreachable-α notes | One details-drawer note at *n* ≤ 5; a factual note when an exact test cannot reach α | `SP7.5` |
| Plain power label | "Power at *n* = 24" instead of "Achieved power", plus a planning-only note | `SPD8` |
| Fixed parameters vs. bounds | Fit summaries report fixed parameters separately from constrained ones | `SP6.2` |
| Quietness pass (initial) | Result-sheet notes trimmed to one plain, dismissible sentence | `SP10` |

### Wave 2a — Reproducibility guard

| Feature | Users get | IDs |
|---|---|---|
| Explicit method and seed persistence | Saved files record method, correction, error bar, RMST-horizon provenance, and seed; old files reopen unchanged | `SP4.3`, `SP8.1` |

### Wave 2b — New defaults (new analyses and graphs only)

| Feature | Users get | IDs |
|---|---|---|
| Welch-first unpaired comparisons | Welch's *t* and a single Welch ANOVA by default; equal-variance tests one choice away | `SPD14` |
| Family-wise follow-up defaults | Games–Howell, Tukey, Dunnett, or Holm by question; full family always shown | `SPD15`, `SP8.6` |
| Points + 95 % CI graphs | New group graphs show points with a 95 % CI; no bar at *n* ≤ 3 | `SPD13` |
| Explicit equivalence bounds | No ±0.5 prefill; optional "Why these bounds?" carried into reports | `SPD9` |
| Survival absolute measures | Median survival with CI beside the hazard ratio; RMST needs a user-set horizon | `SP1.7`, `SP3.2` |
| SE-driven rounding | Displayed digits follow each estimate's uncertainty; `I6.10` updated to the adaptive *P* schedule | `SPD1` |
| Fold-change ratios | Positive log-scale comparisons lead with a ratio and asymmetric CI | `SPD16` |
| "Why this default?" | A short reason and a reviewer-ready sentence beside each opinionated default | `SP10.4` |

### Wave 3 — Design provenance & unit integrity

| Feature | Users get | IDs |
|---|---|---|
| Optional study fields | Intent (pre-specified / exploratory), experimental unit, and target estimand, reported as "unspecified" when left blank | `SPD11`, `SP8.5` |
| Pre-specified ROC cutpoint | A user-entered threshold with its accuracy measures; data-chosen cutoffs labelled exploratory | `SPD12` |
| Exclusions and normalisation | Per-group exclusion reasons; one quiet note on one-sample tests of control-normalised data | `SP5.1`–`SP5.3`, `SPA18` |
| Nested-graph guardrails | No inferential bars from technical replicates of one unit; no mixed summary levels | `R24.8` |
| Unit-count legend line | "*n* = 4 mice; points are wells; bars show 95 % CI of unit means" | `SP2.3` |
| Independent-run workflow | Run-blocked summaries with each run's contrast beside the pooled estimate | `SP3.6`, `SP3.7` |
| Individual trajectories | Per-subject lines for serial measurements | `SP2.4` |
| Quietness pass (final) | Remaining banners and tooltips audited | `SP10` |

### Wave 4 — Curve fitting & dose–response (waits for curve fitting to unpin)

| Feature | Users get | IDs |
|---|---|---|
| ROUT all-points comparison | The all-points fit one click away; the filtered fit labelled post-selection | `SPD4` |
| Robust-fit uncertainty | Parameter SEs and CIs in pure robust mode (method per Wave 4 design call) | `SPD10` |
| Dose–response guardrails | Exact dose 0, Sebaugh bend-point check, relative vs. absolute EC50, *R*² paired with residual diagnostics | `SP6.1`–`SP6.7` |
| Fit diagnostics and wording | Neutral status for non-rejecting fit diagnostics. AICc wording and display-only labelling for linearising transforms follow verification of the provisional clauses. | `SPD3`, `SP6.5`, `SP6.6`, `SP7.3` |
| Curve parameter contrasts | ΔlogEC50 and other differences with CIs from the joint fit; pairwise table for 3+ curves | `R26.16` |
| Two-stage independent curves | One fit per experiment and a screening view that keeps each run visible. Scientists choose which runs or matched pairs to pool and the report records the choice and the independent count. | `R26.17` |

### Wave 5 — Fast-follow

| Feature | Users get | IDs |
|---|---|---|
| One-click sensitivity comparison | Side-by-side with/without exclusions, parametric vs. rank-based, or fit weightings | `R26.12`, `SP5.4` |
| Design analysis in Power Studio | Type S error and exaggeration ratio for a user-supplied external effect | `R26.15`, `SP11.1` |

---

## Out of initial scope (deferred backlog)

Parked so the waves above stay shippable; any item can be pulled forward later. The source of each is in the sources file's [*Ideas reported*](statistical-philosophy-sources.md#ideas-reported) table.

| Category | Deferred |
|---|---|
| Robust & nonparametric methods | Trimmed means & Yuen's test (`R26.13`); robust spread, quantiles, and shift function (`R26.14`); common-language effect size; Hedges' *g*<sub>av</sub> / Glass's Δ |
| Pharmacology & clinical workflows | GPCR ligand bias (`R26.18`); native nondetects (`SPA27`); per-subject summary-measure extractor; E-value for relative risk; Model II regression; transform-both-sides and benchmark dose |
| Graphs | SuperPlot preset; estimation plot as suggested graph; equivalence plot; compatibility curves; cumulative-event survival plots and tail curtailment; contingency probability plots |
| Reporting & planning | ARRIVE 2.0 checklist and imported randomisation/power records; nested-design power planning; dose-grid assessment across plausible curve shapes; proportion credible interval; JZS large-*n* coverage |
| Public website | Publishing [`drafts/statistical-philosophy/statement.md`](drafts/statistical-philosophy/statement.md) |

## Verification

Each wave is checked four ways; commands and fixtures are in the [plan](statistical-philosophy-plan.md#verification-plan): independent numerical oracles (`D1`), reopen-vs-rerun fixtures, human-path GUI workflows with accessibility inspection, and behavioural output tests (static text scans only inside existing `cargo xtask` gates, per [`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
