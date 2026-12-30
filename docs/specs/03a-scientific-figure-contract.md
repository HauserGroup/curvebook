# Scientific figure contract

**Scientific and interaction requirements for [R38](../visualisation-philosophy-scope.md).** This note describes the information needed by the four workflows. Names describe responsibilities. They do not reserve Rust types, commands, dependencies or file fields.

## Product decisions and boundaries

The [roadmap](../ROADMAP.md#scientific-figures-and-comparisons-r38) separates pre-1.0 requirements from later extensions. Phase 0 proves accounting first. Use the blocked example to establish the result route. Before 1.0 apply it to eligible paired and independent tests, and verify family forests, nested displays and linked diagnostic plots under [spec 03](03-scientific-figure-essentials.md). Extend interactive previews and specialist diagnostics through 1.x.

- Graphing an eligible result opens estimation by default. Running an analysis creates no graph. Table graphs remain descriptive and conventional views stay directly accessible.
- Resolve suggestions from explicit context. A dismissal applies to the relevant graph and condition across redraws and reopening. Suppress optional advice when consequential warnings need attention. Test that dismissal never changes a result, its presentation or a mandatory qualification.
- Keep optional study facts persistent and reusable. Verify a three-column graph with no declarations at 89 mm without a formatting pass. Check that sharing, restyling and returning do not change source membership.

## 1. Start with one question

Ten responses were recorded and eight entered a fit. Why does the graph show only five points?

Use the [visibility fixture](#a-checkable-visibility-fixture) first. Trace the ten records through selection, analysis and display. The first implementation needs one fit, one series, an accessible table and enough generated text to explain the two exclusions and three domain omissions. Treat the other cases below as constraints on future extensions.

For the later blocked example, ask which dishes contributed to Drug 1 minus Control and how they were related. Resolve that question twice in the blocked example. First graph the table with day links and no analysis. Then graph the selected result. The second view gains a contrast and its uncertainty. The first remains descriptive. Neither action changes the input table.

A minimum record for that contrast identifies the source table and selection, day and treatment bindings, result and comparison, numerator or minuend and reference, response units, estimate, interval definition, contributing sets when available and the panel displaying it. The label “Drug 1” alone cannot identify any of these across projects, panels or renamed groups.

### Comparison actions and their limits

Extend the contract in workflow 2 with **Show difference**. The first graph still opens directly from the active table. Resolve a related view only when the scientist requests it. Use the same eligibility rules for pointer, keyboard and headless requests.

**Preview.** Bind the selected series by identity and show their order as A minus B. Match by identified dose after validated unit conversion. For example c, the point at 4 nM links to both responses and reads “60% minus 35%, +25 percentage points”. Share X across panels, give the difference its own labelled Y axis and mark zero. Selecting a gap identifies both inputs. Selecting an input identifies its counterpart or explains why one is absent.

**Return or keep.** Opening, reversing and closing a preview leave the original graph, project history and saved selection unchanged. Restore the original focus, range and selected dose on return. Keeping a view is an explicit, undoable engine action. Retain the source identities, operation, direction, matching rule and any linked result. Recompute from the sources after an edit. If a link breaks, report it rather than substituting a series with the same name.

| Condition | Required behaviour |
|---|---|
| A dose occurs on only one side | Keep the source observation visible. Leave a gap and give the reason in the exact-value table. Never substitute zero or join across the gap. |
| A dose repeats on either side | Use declared correspondence or an explicitly chosen summary. Otherwise explain the ambiguity. Equal dose identifies a shared X value and alone cannot establish biological pairing. |
| Units or references differ | Resolve a valid conversion and common reference or explain why the operation is unavailable. Two percentages normalised to different controls need their references made explicit before comparison. |
| Summary values have separate intervals | A descriptive difference may be available. Never subtract interval endpoints or infer a paired interval. Display inferential uncertainty only from a matching analysis. |
| Filters, exclusions or inputs change | Re-evaluate the selected population and each match. Distinguish a hidden input from an excluded input. A change to framing alone cannot change a calculated difference. |

For Phase 3, extend the same behaviour one question at a time.

- **Ratio.** Require comparable quantities with a meaningful ratio and an identified denominator. Use the underlying values even on transformed display axes. A zero denominator gives an undefined result with a reason. Preserve a valid zero numerator on a suitable scale. For positive ratios prefer a log scale labelled in original ratios with equality at one. At 4 nM the response ratio is 60/35, distinct from both the 25 percentage-point difference and a potency ratio.
- **Fit assessment.** Use the selected fit's own residuals and identify their definition. Maintain the observation link in both directions. An excluded point has no fitted residual unless the result explicitly provides an appropriate diagnostic.
- **Model comparisons.** Use a current linked result for the chosen contrast and reference. Two fitted curves alone do not supply a relative potency interval. Offer analysis setup separately when supported. Opening a view never runs a new analysis.

**Regression checks.** Reverse A and B twice. The signed difference changes sign and returns to its original value. A positive ratio becomes its reciprocal. Shuffle unrelated rows while retaining dose IDs and check the same matches. Delete one input, duplicate a dose and change a reference in separate tests. Verify the explanation visually and non-visually. Compare project state before and after cancelling the preview, then keep it, reopen it and undo a subsequent source change.

## 2. Resolve facts in two stages

| Stage | Inputs and responsibility | Output |
|---|---|---|
| Scientific interpretation | Resolve source selection, recorded observations, declared design, transformations and the selected analytical result. | Units, membership, estimates, methods, support and provenance available without drawing. |
| Display resolution | Apply graph mappings, scale domains, breaks, filters, aggregation, layout and output context. Record each decision where it happens. | Representation, visibility, omissions and the qualifications needed for this particular view. |

Combine these facts for a specific figure revision. Generate the drawing, caption, accessible description and exact values from that revision. Do not recover observations by counting primitives. A curve can contain hundreds of vertices and represent eight fitted responses.

**Proposed ownership within the [existing layers](../architecture.md)**

- **Document.** Store author choices and source relationships. Preserve existing analysis records. Keep derived prose, display counts and export decisions out of authoritative project state.
- **Analysis and transformation.** Own the estimates, uncertainty, filters, fit support and calculation history. Extend their results when a necessary fact cannot be recovered faithfully. Never refit inside a caption or chart.
- **Chart and chart-core.** Resolve facts deterministically alongside existing chart and layout compilation. Keep warnings, plotted-point source links, resolved domains, hit targets and rendered custom bracket labels on [ChartScene](../../crates/chart-core/src/scene.rs). Share the underlying decisions with figure consumers as they are made. No existing scene fields need to move. Start with the narrowest shared path that answers the first question. Avoid a second chart implementation.
- **Language.** L2 produces typed facts and clause roles. The engine or client uses L4 [localisation](../localization.md) to supply wording, plural forms and number formatting before final text layout. Pass resolved strings to the compiler and document writers. Keep exact numeric values independent of locale and reuse the same language choice for preview and export.
- **Methods and export.** Methods can consume scientific facts without fonts, layout or a scene. When a figure is supplied, attach its resolved display accounting separately. Export adapters encode the supplied facts without selecting methods or inventing descriptions.
- **Engine and clients.** Use the engine for persistent edits, undo and redo. Desktop, CLI and MCP inspect the same resolved facts. Follow the [extension guide](../extending.md) for any new commands and workflow tests.

Resolve all outputs against one consistent source revision. If data changed while an analysis was pending, withhold fresh analytical claims until a matching result exists. Preserve author prose. Identify a stale or unavailable result in the inspector and preflight. Never pair yesterday's interval with today's measurements as a current comparison.

## 3. Distinguish declaration, structure and uncertainty

| Knowledge | Safe statement | What remains unknown |
|---|---|---|
| Three nested groups with 100 values each | “Three groups of 100 measurements” | Whether the groups are independent or what they represent |
| Groups named cultures | “Three cultures” | Whether the experiment independently replicated cultures |
| Cultures declared independent for this comparison | “Three independent cultures” | Other design details the author has not supplied |
| Three supplied means without underlying data | “Three supplied means” | Numbers and identities of contributing observations |

Allow optional table declarations before analysis. Separate a unit name from a binding that identifies members, from the allocation unit and from independent replication for a particular comparison. Use explicit identifiers where present. Respect positional pairing where the table defines it. A reorder can change positional pairing.

Treat nouns suggested by [nested table headings](../../crates/chart-core/src/column_grouped/nested.rs) as unconfirmed until accepted. Test neutral headings and suggestive headings such as “Mouse 1”. Neither establishes the unit. Accepting a name does not assert independence.

Copy compatible declarations into a new analysis as editable defaults. For the six-day case record allocation to dishes, day as block, and six independent within-day differences per treatment contrast. For each group or contrast give the count, what it counts and the source of that knowledge. The saved analysis and result govern claims about what ran. The existing [analysis metadata](../../crates/doc/src/analysis.rs) can supply wording and intent. A free-text name cannot establish membership. When a table declaration changes, flag affected discrepancies and offer review. Never rewrite a completed analysis silently.

Resolve quantity at the series or layer before negotiating a shared axis. Keep the quantity, units, reference, valid bounds and scale transformation separate. A log axis supplies no evidence of a ratio. A shared axis cannot give a range bar an amount baseline. Link the denominator to its source selection, transformation and calculation settings. Identify whether normalisation occurred before analysis or only for display. Switching display units must preserve fitted parameters in their original calculation units.

## 4. Account for membership before comparing counts

Each count needs a population, unit of counting, scope and source. Keep recorded inputs per selection, analytical membership per result or contrast and representation per panel and layer. Compare counts only after establishing compatible units and populations.

The [existing analysis accounting](../../crates/doc/src/result/accounting.rs) distinguishes complete pairs, blocks, fitted observations and other quantities. Preserve its omission precedence. Aggregate totals alone cannot identify which records contributed. Where identities are unavailable, report the verified aggregate and the limit on drill-down. Add authoritative membership upstream when the workflow requires it.

Reuse [ScaleDiagnostics](../../crates/chart-core/src/scales/mapping.rs) where mapping decisions occur. Expose structured reasons before formatting warnings. A zero skipped on log Y also increments the non-positive counter. In the fixture below expect three non-positive responses including one zero, never four omissions. Separate mapping events for ticks, curves, repeated passes and error bars from unique measurement identities. Scope those identities by series and layer before combining them.

A reported bound can coexist with exclusion. Round-trip an excluded below-limit value, remove the exclusion and recover its original direction and limit. Keep the full exclusion history in the project and methods report. Summarise consequential counts and reasons in the caption.

### A checkable visibility fixture

Use ten identified responses with positive predictor values. Fit a straight line to the active raw responses. Change only the response display scale.

| Record IDs | Responses | Enter fit | Visible as points on log Y | Reason |
|---|---|---|---|---|
| 1–2 | 4, 6 | No | No | Explicitly excluded and hidden |
| 3–5 | −2, −1, 0 | Yes | No | Outside the display domain |
| 6–10 | 2, 4, 6, 8, 10 | Yes | Yes | Positive and inside the frame |

Use the record ID as X. Count points independently of the visible portion of the fitted line. Switch excluded marks on and expect seven points, including two marked exclusions, with eight responses still fitted. Hide them again, restore linear Y and expect eight. Show all ten on linear Y with the same fit. Apply a manual frame and a break separately. Check the specific additional omissions each time.

- A record can be excluded and visible, imputed and clipped, or represented in both a point layer and a summary. Keep measurement status, analysis inclusion and display status independent.
- Preserve multiple relevant reasons, assigning one primary reason per omitted member within a given reconciliation. Do not add a layer count to a panel total without checking overlap.
- Six pairs can produce twelve points and six links. Three culture means can represent 300 cells. A density can represent every cell while drawing no individual cells. Keep represented membership distinct from individually visible measurements.
- Retain source references through sorting, renaming, normalisation and panel reuse. If a binding breaks, show it as unresolved. Never silently attach it to the next row or a similarly named series.

## 5. Edit captions without losing the science

Start with ordinary readable text. Let an author edit surrounding prose while linked values or clauses update with their sources. Make ownership visible on focus and available to a screen reader. Keep template syntax out of normal editing. Reuse typed span bindings and stale-source checks for live equations, result values and explicit file tokens. A dynamic file token needs the author’s choice and never enables export metadata. Prototype the interaction before choosing a widget or reusing [template hooks](../../crates/chart-core/src/scales/template_hooks.rs).

| Author action or source change | Expected behaviour |
|---|---|
| Leave a caption automatic | Regenerate relevant factual clauses for the selected comparison. Do not infer causation. |
| Edit prose around a linked clause | Preserve the prose. Update the linked clause, including grammar, units and direction. |
| Replace “six complete days” with literal wording | Preserve the wording and its former dependency. Flag it for review if that count changes. Do not search arbitrary prose for numbers. |
| Remove an optional unit placeholder | Respect the choice. Keep the underlying unknown available in the inspector. |
| Remove a required interval definition | Restore the qualification on the figure if necessary. Do not treat the edited caption as carrying it. |
| Reset, undo, translate or reopen | Preserve ownership and reviewed state. Localise generated clauses without translating author prose. |

Bind facts to the result, comparison, panel, group and counting unit. Test unequal group sizes, then change just one group. For overridden facts retain the last reviewed typed value and unit alongside the binding, so the inspector can show “6 complete days → 5 complete days”. Keep a digest alone only where no previous-value display is promised. Identify generated and author-edited spans in the project and inspector. List overridden facts and pending changes in export preflight. Prefer whole clauses where grammar changes with the count.

**Upgrade policy.** Automatic captions may adopt improved wording on reopen. Preserve the underlying choices, author prose, live bindings, optional omissions and last reviewed values. A wording-only change must not trigger a scientific change alert. Keep author text and valid appearance stable under [F2.11](../figure-design.md#25-saved-projects). When an invalid mark is withheld, omit dependent automatic claims from live output and flag affected author wording for review without rewriting it. Test a locale change and a version upgrade independently.

Review and dismissal have distinct meanings. A dismissed reminder should not certify stale text. Flag subsequent material changes again. An entirely custom paragraph can receive a general source-change notice. Do not claim to verify its scientific interpretation.

## 6. Output contexts and the shared scene

Apply [Figure Design](../figure-design.md) F1.2 and F4.5 together. Keep labels by default. A destination never strips a label. An author may choose to move a duplicate definition into a visible attached caption. Compile that composition once for preview and export. All backends draw the same scene. Headless callers must explicitly select the same composition and be able to inspect it before export.

| Output context | Behaviour |
|---|---|
| Standalone image, clipboard image, detached sidecar or slide notes | Keep interval and unit labels, relevant sample sizes, omission counts and reasons, and the qualifications needed to interpret the comparison. Use a compact key or visible caption within the composition if needed. |
| Visible attached document, slide or layout caption | Allow moving only verified duplicates into the attached text. Keep units, axis breaks, extrapolation cues and comparison counts on the marks or figure. |
| Interactive canvas | Keep optional advice and review controls in the inspector. Preview exactly what will be drawn. |
| Accessible output | Preserve figure and caption information, including essential author edits. Provide an overview, exact values and an explanation when no points can be drawn. |

If attached text is removed, stale, clipped or incomplete, invalidate the reduced-label preview. Restore the relevant labels in a fresh preview before export. If the context cannot fit legibly, explain what is missing and offer a larger layout or captioned output. Never silently alter saved graphs. Check both the default and explicit choice across backends.

The [DOCX writer](../../crates/format-xlsx/src/ooxml/docx.rs) accepts caption text. Both it and the [slide writer](../../crates/format-xlsx/src/ooxml/pptx.rs) use a display name for picture descriptions at the reviewed baseline. Verify the full path from selected result to spoken output. A name, metadata field or text sidecar alone does not demonstrate accessible reading order or table access.

### Minimum export evidence for R38.14 before 1.0

| Format | Required evidence outside CurveBook |
|---|---|
| DOCX | Read the visible caption, meaningful description and associated exact-value table in order with a screen reader. Record the reader, application and versions. |
| PNG | Keep the detached image interpretable. Verify the associated description, caption and exact values in an accessible companion. |
| SVG and PDF | Check standalone labels, crop and preview fidelity at 89 mm. Verify accessible recovery through the companion for each format. Record any limits of the file itself. |

Use the same figure revision and an unambiguous figure identifier for each companion. Recover 10/8/5 and the signed 4 nM difference with the project closed. This is an explicit export route. Ordinary graphing and single-image export gain no mandatory setup or unsolicited files.

In 1.x, R38.25 tests SVG descriptions and navigation, R38.26 tests PDF tagging, reading order and alternatives, and R38.27 extends sharing to slides, clipboard and sidecars. Report native support only where verified. In the application test focus restoration after drilling down and returning. Pair screenshot checks with accessibility inspection under [Interface Design §9](../interface-design.md#9-non-visual-accessibility).

## 7. Decisions to earn through the first implementation

1. **Scientific invariance.** Check source and result identities as well as numerical equality before and after palette, typography, size, legend and style-copy changes. Permit changed placement and disclosed aggregation. Test selection, analytical transformation and display-only transformation as distinct operations.
2. **Durable state.** List facts that cannot be regenerated after reopen. Test identity after duplication, deletion, undo and panel rearrangement. Measure the cost of retaining membership on a large table and avoid copying full source rows per mark.
3. **Future measurement storage.** Before rc.1 verify that later bounds, visits, imputation and dates can be added without reinterpreting existing cells. Under R38.28–29 compare sparse and cell-level representations for memory use, sorting, copying, text round trips and older readers. Keep expected visits independent of measured values. Follow the [file format rules](../file-formats.md).
4. **Accessible evidence.** Demonstrate the 10/8/5 reconciliation, then check the signed 4 nM gap in the next workflow with no project open. Record the reader, format and steps. Distinguish a verified gap from an untested path.
5. **Scope boundary.** If the visibility example needs a missing analysis fact, identify its owner and the smallest change that would supply it. Defer speculative fields, new crates and general APIs until a second workflow demonstrates the need.

The Phase 0 review should leave a reproducible visibility example, a list of facts and their sources, results for each attempted check, and a short decision on durable storage. Use these findings to refine later items before generalising.
