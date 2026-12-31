# From first table to published figure

**Unified development plan.** This plan supersedes the [capability specifications draft in #764](https://github.com/HauserGroup/curvebook/pull/764) and the [scientific figure programme draft in #768](https://github.com/HauserGroup/curvebook/pull/768). Use the [roadmap](ROADMAP.md) for all implementation claims. Implementation and release sign-off remain open.

A scientist pastes a table, makes a graph and exports it at 89 mm without a formatting pass. If they run an analysis, the result records which observations contributed, what was estimated and where inference stops. When they choose **Graph Result**, the figure can show the comparison and its source observations together. The same facts survive a changed exclusion, a saved project and a detached figure.

The first integrated workflow starts with a small dataset. **Ten responses were recorded, eight entered the fit and five are visible on log Y.** Switching back to linear Y must recover the eight without refitting. If any two surfaces disagree about which observations or why, fix the shared calculation before building more graph types.

## Fix existing output first

Start these [figure checks](ROADMAP.md#r3843-check-the-source-of-linked-estimation-intervals) and [analysis checks](ROADMAP.md#r3928-check-survival-limits-at-the-calculation-boundary) alongside the baseline. A source location is a lead. Require a failing example on the current claim base or document why the behaviour is already safe. No new graph type, storage decision or broader editor is a prerequisite for reproducing a problem. Keep the corrective PR narrow and feed its fixture to the downstream owner.

| Risk | Immediate claim | Where to repeat the check |
|---|---|---|
| A plotted interval or residual comes from the wrong method or data | R38.43 and R38.44 | R38.15, R38.37 and R38.39 |
| A survival boundary looks certain or a bad time hides valid rows | R39.28 and R39.32 | R39.23–24 |
| Apparent ROC inference, unsupported fit bands or unexplained categorical limits | R39.29, R39.30 and R39.33 | R39.13, R39.18 and R39.11 |
| A formula replaces entered data or tied X values are averaged silently | R39.4 and R39.12 | R39.27, including headless entry points |
| A stored power hook breaks on recalculation | R39.31 | R14.9, then R40.25 for explanatory copy |

## Where to start

[Claim one item in the roadmap](ROADMAP.md#how-to-use-this-file). Each **Owns** field assigns the complete requirements listed there. The [specifications](specs/README.md) define the behaviour, the [figure scope](visualisation-philosophy-scope.md) defines the product choices, and the [figure contract](specs/03a-scientific-figure-contract.md) gives worked examples. Record completed behaviour in [status](STATUS.md) and the as-built guides. Do not reopen an existing capability solely because an audit pointer predates a fix.

These claims can begin independently. Coordinate shared registry and file edits before parallel work.

| First claim | Deliverable | What it unlocks |
|---|---|---|
| [R38.1](ROADMAP.md#r381-baseline-everyday-graphing-and-figure-evidence) | Record ordinary graph creation, the 10/8/5 fixture and saved appearance. | Input membership, visible marks and publication checks |
| [R38.2](ROADMAP.md#r382-decide-storage-before-the-release-candidate) | Decide the minimum durable study, analysis, caption and appearance facts. Test older-reader behaviour. | One migration strategy for both tracks, with transient previews kept out of saved files |
| [R39.1](ROADMAP.md#r391-preview-import-before-committing-cells) | Make preview and commit agree on the same delimited input. | Missing and excluded values through paste, refresh and export |
| [R39.4](ROADMAP.md#r394-protect-manual-data-during-formula-edits) | Confirm overwrites of entered values and prove cancel and undo. | Safe formula editing |
| [R39.12](ROADMAP.md#r3912-explain-undefined-means-and-tied-abscissae) and [R39.16](ROADMAP.md#r3916-format-results-without-changing-values) | Separate reasons for unavailable statistics from choices about displayed precision. | Consistent results and reporting |

## Order of integration

1. **Establish the baseline.** Keep correctness checks independent. Serialise edits to shared schema, registry and renderer files even when their claims are independent.
2. **Verify the ordinary path twice.** After R38.6, R38.8, R38.9 and R38.41, repeat the five everyday tasks against R38.1. Record interruptions, formatting repairs and keyboard regressions. Repeat at R38.17 on the final output.
3. **Prove the two handoffs.** Resolve style and physical width in R38.41–42 before comparing preview and export in R38.14. Bind direction and subject IDs in R39.7–8 before testing blocked, independent and paired paths in R38.15–16 and R38.37. The blocked example uses block identity, even when a tidy subject picker exists.
4. **Freeze only with evidence.** R14.9 joins the two reviews below. On signed builds R10.24 records actual screen-reader behaviour separately for each platform.

## Integrate by scientific question

The rows describe review scenarios. The dependency lines in the [roadmap](ROADMAP.md#order-and-dependencies) determine when work can start. The earlier R38 numbers stay stable, including the two review items. Larger numbers sometimes supply prerequisites.

| Question | Producer → consumer | Evidence to bring to review |
|---|---|---|
| Where did the points go? | R38.3 resolves membership. R38.4 records visibility. R38.5–6 and R38.9 use those facts in captions and exact values. R39.17 uses the same accounting in regression. | Match identities and reasons in 10/8/5. A hidden point remains distinguishable from an excluded one. |
| Did the treatment help on the same day? | R39.7–8 and R39.14 establish direction, pairing and factorial results. R38.15–16 prove the blocked route. R38.37–38 extend it to paired, independent and family views. | Recover +2.5 and +4.5 from the linked result. After one exclusion distinguish five complete blocks from 17 available dishes. Use the asymmetric control to detect misassigned intervals. Verify simultaneous, marginal and omitted intervals. |
| What was replicated? | R38.7–8 collect optional declarations. R38.35 uses them in nested figures. R38.36 exposes individual values on boxes and violins. | Three cultures of 100 cells show three prominent summaries. Without declared independence the caption describes grouping only. At three independent units the default descriptive interval is absent. Preserve a chosen interval. |
| Can I trust this curve? | R39.17–22 supply fit status and diagnostic coordinates. R38.11 and R38.39–40 draw support and linked diagnostics. | Check extrapolation, saturation, exact and near-exact fits in different units, weighted residuals and unavailable rows. Changing the view never selects another model or drops an observation. |
| Can someone read this away from the project? | R38.10, R38.12–14 and R38.41–42 handle baselines, definitions, comparisons, appearance and final size. | Print at 89 mm. Verify “3 of 10” on a selected subset, its selection rule in the caption, an edited caption and a detached image. Repeat with just eight estimable. Read the DOCX and image companions outside CurveBook. |

## Decisions across the two drafts

- **Graph creation stays explicit.** Table graphs are immediate and descriptive. Graph Result opens estimation for an eligible comparison. A contrast needs a real result. A conventional view remains directly available. FIG-B11 offers volcano and ROC companions on request. EW-B03 starts unchecked. Neither creates an extra sheet as a side effect of running an analysis.
- **Advice stays quiet.** Offer at most one relevant suggestion in the inspector, explain the reason and respect dismissal. Warnings about missing marks and the qualifications needed to read a result survive dismissal. Study metadata is reusable and optional. It never becomes a setup wizard.
- **Each scientific fact has one producer.** Analysis code supplies estimands, units, direction, coverage, membership, residuals and reasons for absent values. Chart code records what it drew. Captions, reports and accessible values consume these records. A renderer cannot substitute a bootstrap interval, raw column or reconstructed pair for missing analysis output.
- **Preview exactly what will leave the application.** Resolve size, crop, text mode and caption placement before preview. Export the same scene. Only a deliberately composed visible caption may carry duplicate definitions. Restore required labels if it loses the facts. File metadata stays opt-in and separate.
- **Stabilise everyday behaviour first.** Preserve saved methods, existing figure styles and headless-only settings. New desktop choices exclude retired methods and invisible statistical defaults. Keep the [admission test](specs/README.md#2-the-u13--dp25-admission-test) for new controls and the [product boundaries](specs/boundaries-and-non-goals.md) for parked or excluded work.

## One release decision

For each pre-1.0 claim, record the concrete risk of deferral in its PR. Does it protect a scientific conclusion or entered data, settle a compatibility commitment, or lock a consequential default? If none applies, name the everyday task or release check that would fail without it. Keep optional refinements separable. The first candidates to move if the gate needs narrowing are formula search (EW-A07), bulk style editing (FIG-A10), crop controls and the outlines picker (FIG-A11). Keep overwrite protection, saved appearance and final-width verification independent of those conveniences. Any change of horizon requires an explicit scope decision.

The pre-1.0 gate includes all **30 blockers and 26 foundations** from Phase A. Blockers address scientific correctness, data integrity and essential operation. Foundations settle behaviour or persisted choices that would be expensive to change after the freeze. Both require evidence. The counts describe requirements. One PR may cover several related requirements. R38 also covers workflows and verification beyond the numbered specifications.

| Review | Scope | Exit |
|---|---|---|
| [R39.27](ROADMAP.md#r3927-verify-the-scientific-and-desktop-release-baseline) | 31 scientific and 14 everyday requirements | Verify inputs, results, reporting, simulation, planning and survival alongside the linked examples. Include the cross-cutting multiplicity and contingency checks. |
| [R38.17](ROADMAP.md#r3817-verify-the-publication-and-everyday-defaults) | 11 figure requirements plus the R38 foundation | Verify the [five everyday tasks](visualisation-philosophy-scope.md#protect-five-everyday-tasks), new comparison paths, publication output and saved-project regressions. |
| [R14.9](ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate) | Both reviews and [compatibility policy](specs/04-1x-compatibility-and-extensibility.md) | Rehearse migration and refusal, freeze schema and defaults at rc.1, then complete the existing RC soak and signed cross-OS QA under R10.24. Keep R12.20 separate. |

**At rc.1**, pin the [compatibility contract](specs/04-1x-compatibility-and-extensibility.md#1-overview--10-stability-freeze-contract-r149) for files, published automation, scalar keys and saved results and appearance. A known correction can warrant a focused advisory on a historical result. Preserve the stored numbers until an explicit recalculation. A later save date cannot establish which calculation ran. Preserve valid geometry and frozen snapshots. Apply [F2.11](figure-design.md#25-saved-projects) to invalid live marks, explain omissions on reopen and export and offer explicit recovery.

**In 1.x**, prioritise two related groups of work. First extend comparison previews from the current selection. Use the matched-dose example to prove the +25 percentage-point gap at 4 nM, reversible direction and cancellation without a history entry. Add ratios, nested drill-down, model comparisons and specialist displays. Next, coordinate measurement status and dates with import, aligned panels, accessible navigation and publication outputs. R40.68 verifies workbook export and reimport after R38.28 supplies bounds and R40.65 supplies dates and durations. Independent capabilities can proceed as their prerequisites land. R38.34 reviews the four figure workflows. It does not gate unrelated capabilities.

The 184 Phase B requirements have individual owners across [R40](ROADMAP.md#additive-capabilities-r40), R38 extensions, R34.6 and R26.12. R34.7 retains only distinct follow-ups. R34.8 is done. R24.1–2 hold residual requests outside the committed set. Preserve the difference between manual-exclusion sensitivity and the parked automatic-elimination comparison. No Phase B feature is required to cut rc.1.

## Evidence for completion

1. Attach the requirement IDs, input fixture, expected result, observed result and remaining limits to the owning PR. Separate new work from behaviour already proved. Split an oversized claim in the roadmap before parallel implementation, keeping a single acceptance owner.
2. For numerical changes provide the D1 citation, independent oracle, tolerances and degenerate cases. For defaults state what the evidence supports, where judgement enters and which alternative stays available.
3. Exercise every affected entry point, including desktop, CLI and MCP where applicable. Use engine mutations, five-stage desktop workflows, keyboard checks and paired visual and accessibility inspection. Record actual print and screen-reader observations separately from automated checks.
4. Verify undo, reopen, source edits and old fixtures. A reviewer should be able to trace a changed cell through the result, plotted mark, caption and export. A failed or untested claim stays open.

## Source drafts

The comparison used v0.5.0 at `de6208e13`, #764 at `c1bce471b` and #768 at `f1e9208b1`. The [specifications](specs/README.md), [figure scope](visualisation-philosophy-scope.md) and [claim queue](ROADMAP.md#order-and-dependencies) form a single planning change. The original drafts remain useful for tracing decisions.
