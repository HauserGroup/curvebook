# CurveBook Boundaries, Non-Goals & Backlog

Not every omitted capability is a "permanent non-goal." CurveBook separates what it refuses to build—and what it deliberately defers—into **four distinct categories** with different grounds and different revision bars:

| Category | Disposition | Basis | Revision Bar |
|---|---|---|---|
| **1. [Scientific Integrity Non-Goals](#1-scientific-integrity-non-goals)** | `Reject` *(scientific-integrity)* | [`SP1`–`SP11`](../statistical-philosophy.md), [`VP1`–`VP8`](../visualisation-philosophy.md), [`F1`–`F6`](../figure-design.md) | **Hard scientific boundary.** Revisited only if peer-reviewed statistical or perceptual consensus changes. |
| **2. [Security, Privacy & Clean-Room Boundaries](#2-security-privacy--clean-room-boundaries)** | `Reject` *(security-cleanroom)* | [`AGENTS.md` §1](../../AGENTS.md#1-hard-rules-must), [`clean-room.md`](../clean-room.md) | **Non-negotiable policy boundary.** Protects user privacy, local-only execution, and clean-room legal standing. |
| **3. [Product-Identity Boundaries](#3-product-identity-boundaries)** | `Reject` *(product-identity)* | [`DP2.5`](../design-philosophy.md#dp25-grow-capability-without-growing-complexity), [`U13`](../interface-design.md#114-complexity-review-u13), [`DP3`](../design-philosophy.md#dp3-the-work-carries-the-weight) | **Deliberate scope discipline.** Protects everyday speed and clarity; every boundary states what CurveBook provides instead. |
| **4. [Headless-Only, Consolidated & Demand-Gated Backlog](#4-headless-only-consolidated--demand-gated-backlog)** | `Backlog` *(unscheduled)* | [`DP2.4`](../design-philosophy.md#dp2-a-known-place-for-everything), [`U10`](../interface-design.md#11-usability-guidelines), [`U13`](../interface-design.md#114-complexity-review-u13) | **Not rejected.** Kept off desktop chrome, folded into existing controls, or parked until real user demand passes the U13 admission test. |

These three permanently declined boundary tiers—together with the unscheduled `Headless`, `Consolidate`, and `Demand-gated` backlog themes in §4—complement the **240** single-sourced requirements (**56 Proposed Before 1.0** [`30` Release Blockers, `26` Foundations] / **184 After 1.0**) specified in [`01`–`04`](README.md#4-specification-index). All committed capabilities follow [`README.md`](README.md)'s strictly binary **Before 1.0** (`Pre-1.0`) vs. **After 1.0** (`1.x`) release boundary with zero calendar or effort estimates.

---

## 1. Scientific Integrity Non-Goals

These capabilities are declined because they actively mislead readers, corrupt data-to-result traceability, distort visual magnitudes, or encourage invalid inference under CurveBook's [Statistical Philosophy](../statistical-philosophy.md) and [Visualisation Philosophy](../visualisation-philosophy.md).

### 1.1 Pretest Gating, Binary Thresholds & Data-Driven Method Switching

- **Normality pass/fail verdicts and threshold pickers (`SP3.3`, `SP3.4`, `SP7.3`):** Reporting normality tests with binary pass/fail verdicts, summary labels, or configurable pass/fail significance levels treats non-rejection as proof of normality and invites invalid pretest switching. *Instead:* CurveBook reports the diagnostic test statistic, numeric *P* value, and Q–Q plot without pass/fail gates or method prescriptions.
- **Post-hoc observed power for performed tests (`SP11.1`):** Computing observed power from a completed *t*-test's own observed effect size is mathematically redundant with the *P* value and misleads readers into treating non-significant results as evidence for the null. *Instead:* CurveBook provides prospective design analysis (power, Type S error, exaggeration ratio) using an externally supplied effect size, and directs completed studies to confidence intervals and equivalence tests (TOST).
- **Data-driven survival test recommendations and silent tie-method switching (`SP3.2`, `SP3.3`, `SP4.1`):** Recommending a survival comparison test from observed survival results invites *p*-hacking, and silently switching Cox tie-handling algorithms based on observed tie counts violates transparent specification. *Instead:* Dialog guidance explains test weighting by study design, and Cox regression defaults transparently to Efron with explicit alternatives.
- **Auto-running inferential survival tests on data entry (`SP3.2`, `SP5.1`):** Preview curves may draw from survival data, but silently executing confirmatory Kaplan–Meier hypothesis tests upon typing data conflates data entry with planned inference.
- **Dual-omnibus Brown–Forsythe + Welch ANOVA output on desktop (`SP4.2`, `SP4.3`):** Exposing a combined normal or lognormal Brown–Forsythe and Welch analysis that prints two competing omnibus *P* values for a single null invites cherry-picking. *Instead:* CurveBook defaults to Welch's ANOVA as the single primary omnibus test while retaining engine support for reopening saved legacy analyses.

### 1.2 Selective Reporting & Concealing Uncertainty

- **Significant-only or discovery-only result tables (`SP8.6`):** Generating separate tables of only flagged, discovered, or significant comparisons hides non-significant results and distorts family-wise evaluation. *Instead:* Result tables always report every test in the family alongside full family metadata.
- **Hiding adjusted *P* values or reporting threshold ranges alone (`SP1.5`, `SP7.2`, `SP8.6`):** Toggling off multiplicity-adjusted *P* values per comparison, or reporting Dunn post-test *P* values solely as significance ranges, strips essential inferential evidence. *Instead:* Numeric adjusted *P* values always lead.
- **Opt-out toggles for required uncertainty (`SP1.1`, `SP1.4`, `SP1.5`):** Allowing users to hide confidence limits, standard errors, or *P* values in regression or multiple-comparison outputs breaks estimation-first reporting. *Instead:* Primary inferential estimates always carry uncertainty and numeric *P* values.
- **Post-hoc *P*-value cutoff filters and custom star thresholds on comparison brackets (`SP3.2`, `SP7.4`, `SP8.6`, `VP4.8`, `VP4.9`):** Filtering graph brackets to show only comparisons below an arbitrary user-entered *P* cutoff, or inventing custom asterisk *P* thresholds decoupled from the analysis $\alpha$, enables silent selective reporting. *Instead:* Subset display requires explicit author selection with mandatory family accounting (e.g., *"3 of 10 comparisons shown"*).
- **Globally hiding survival number-at-risk tables or graph warning notes (`VP4.6`, `VP7.2`, `VP8.1`, `SP10.3`):** Disabling number-at-risk tables for all new survival figures hides tail support, and a global off-switch for graph warning notes conceals omitted or unplotted observations. *Instead:* Tail support stays visible by default on new survival graphs, and advisory styling tips remain individually dismissible while omission warnings stay distinct.

### 1.3 Silent Data Mutation, Precision Loss & Invalid Model Simplification

- **Silent automatic outlier elimination (`SP5.1`, `SP5.4`, `SP5.5`):** Automatically deleting flagged points without an explicit recorded user step hides data-dependent filtering. *Instead:* Outlier detectors flag candidates only; removal is an explicit recorded action with all-data sensitivity comparison kept accessible.
- **Copying or pasting truncated display precision (`SP1.6`, `SP5.1`):** Offering options to copy or paste rounded display-only digits silently degrades numerical fidelity downstream. *Instead:* Display rounding never alters underlying values; raw copies, pastes, and data exports always preserve full `f64` precision.
- **Unattended silent auto-updating of linked external data (`SP5.1`, `DP4.4`):** Silently mutating an open project when an external file changes on disk risks altering active analyses without the scientist's awareness. *Instead:* CurveBook notifies the scientist of external changes and refreshes only on explicit confirmation.
- **Silently dropping zero-elapsed-time survival rows or normalising endpoints (`SP5.1`, `SP5.2`):** Silently ignoring $t = 0$ survival rows distorts initial risk sets, and stripping the defining minimum and maximum observations during normalisation silently alters *n* and breaks raw-data provenance.
- **Silent case-insensitive merging of categorical levels (`SP5.1`, `DP4.4`):** Merging `"Control"` and `"control"` automatically alters group membership without consent. *Instead:* Level merging is an explicit action in variable management.
- **Dropping zero-variance nested random effects (`SP3.6`, `SP3.7`):** Removing a nested random effect when its variance component hits zero collapses technical subreplicates into independent experimental units and causes pseudoreplication. *Instead:* The design term remains bounded at zero in the model.
- **Decoupling outlier weighting from robust fitting (`SP5.5`, `SP6.6`, `SP8.1`):** Applying chosen weights when flagging outliers while ignoring them during the robust fit produces inconsistent residual scales.
- **Editable result-table column headers (`SP1.2`, `SP8.1`):** Allowing users to rename generated result-table headers risks mislabelling exact statistical quantities (such as relabelling SD as SEM or CI).

### 1.4 Broken Traceability & Detached Statistical Claims

- **Detached or manually edited statistical annotations (`VP4.8`, `VP4.9`, `VP8.2`, `SP1.5`):** Drawing freehand sequences of statistical significance brackets, choosing significance symbols from a picker for unlinked manual brackets, overwriting linked bracket labels with custom text, or pasting detached significance asterisks as live-linked text severs statistical claims from their analysis, test identity, and family count. *Instead:* Statistical brackets stay linked to their analysis results; non-statistical grouping brackets remain clearly distinct author annotations.
- **Unlinking live statistical values or placing unlinked static layout snapshots (`VP8.2`, `SP8.1`):** Converting live statistical text into untracked static strings, or placing graphs on layouts as unlinked snapshots that silently drift out of date, breaks provenance. *Instead:* Explicit sheet freezing locks a sheet deliberately with a visible frozen badge and intact lineage.
- **Auto-hiding graph-feeding result tables or keeping orphaned results (`VP8.2`, `SP8.1`, `DP4.4`):** Auto-hiding intermediate result sheets conceals derived values behind a figure, and keeping orphaned results viewable after deleting their source table breaks traceability.
- **Transferring title text during visual style copy (`F3.2`, `VP8.2`, `DP4.4`):** Copying axis or graph title strings from one figure to another risks mislabelling a different dataset's quantity or units. Titles belong to data semantics, not visual style.

### 1.5 Distorted Visual Encodings & Broken Proportionality

- **Pseudo-3D / waterfall cumulative-offset graphs (`VP2.4`, `F5.2`):** Decorative depth and cumulative perspective offsets distort magnitude reading and violate perceptual fidelity.
- **Rainbow colour maps (`VP5.1`, `F4.10`):** Rainbow scales introduce non-monotonic lightness and false perceptual boundaries. *Instead:* CurveBook ships perceptually uniform sequential and balanced diverging palettes.
- **Floating magnitude bars and unbroken bars across axis breaks (`VP3.1`, `F4.4`, `F5.1`):** Hiding a bar baseline so magnitude bars float—or letting bars run unbroken across an axis gap—creates a lie factor greater than 1. *Instead:* Amount bars anchor honestly (breaking visibly across axis gaps), while genuine min–max intervals use dedicated range/interval bars.
- **Blank-cell bar-spacing hacks (`VP8.1`, `F2.9`):** Inserting dummy empty cells into scientific data tables to fake visual gaps between bars corrupts the underlying dataset. *Instead:* Visual spacing belongs to figure layout controls, never fake data cells.
- **Distorted bubble and pie/donut encodings (`VP2.1`, `VP8.1`, `F5.1`, `F4.3`):** Linear-radius bubble scaling squares perceived area; substituting custom stand-in sizes for non-numeric/missing bubble values fabricates magnitudes; exploding or hiding pie/donut segments distorts part-to-whole comparisons and hides data without accountability. *Instead:* Bubble area scales proportionally to magnitude, missing size values use a distinct no-size marker with a counted warning, and parts-of-whole views preserve every share.
- **Fabricating unmeasured points or hiding gaps (`VP1.2`, `VP8.3`, `F4.8`, `F4.9`):** Forcing connecting lines to originate at `(0, 0)` invents an unmeasured observation, and bridging connecting lines across missing, excluded, or hidden points conceals gaps. *Instead:* Connecting lines span observed measurements only and break visibly at gaps.
- **One-sided confidence/prediction bands and one-sided survival error bars (`VP4.1`, `VP4.2`, `VP4.6`):** Hiding one half of a confidence band, prediction band, or Greenwood/log-log survival interval conceals uncertainty width and asymmetry.
- **Log axes silently changing the plotted statistic (`VP3.3`, `F5.11`):** Switching a display axis to logarithmic scale must never silently replace an arithmetic mean with a geometric mean. Calculation scale and display scale stay strictly distinct.
- **Random point jitter with regenerate buttons (`VP7.1`, `F4.2`):** Random jitter makes repeated exports non-reproducible and invites regenerating layouts until points look favourable. *Instead:* Beeswarm point placement is strictly deterministic.

### 1.6 Statistically Inferior or Obsolete Estimators

- **Asymptotic Wald CIs for difference of proportions (`SP4.1`, `SP6.8`):** Wald intervals suffer severe small-sample undercoverage; CurveBook uses Newcombe–Wilson score intervals.
- **Approximate unweighted-means ANOVA on unbalanced summary data (`SP3.1`, `SP8.1`, `SP8.2`):** CurveBook declines only the legacy textbook **unweighted-means approximation** for unbalanced cells, which obscures the exact estimand. Exact weighted-cell-means Type III two-way ANOVA from pre-summarized `(Mean, SD, n)` summary tables with unequal *n* is explicitly permitted per [`SC-B3.4`](01-scientific-correctness-and-reporting.md) (because cell sufficient statistics $(n_{ij}, \bar{y}_{ij}, s_{ij})$ determine exact pooled $\text{SS}_{\text{err}}$ and exact Type III sums of squares while raw-only diagnostics remain marked unavailable).
- **Obsolete denominator degrees-of-freedom approximations (`SP3.7`, `SP8.2`):** CurveBook does not re-implement retired, unreliable df approximations solely to match legacy software quirks.

---

## 2. Security, Privacy & Clean-Room Boundaries

Under [`AGENTS.md` §1](../../AGENTS.md#1-hard-rules-must) and [`clean-room.md`](../clean-room.md), CurveBook is a local-first, zero-telemetry, zero-egress, pure-Rust application. The following classes of network, telemetry, and external-driver capability are permanently refused on security and privacy grounds:

1. **Background automatic update checks and extended diagnostic upload (`app-settings`):** CurveBook never phones home, checks for updates silently, or transmits diagnostic telemetry. Offline startup and crash logs remain strictly local.
2. **In-app "Check for Updates" network polling (`app-settings`):** CurveBook contains no HTTP client crates and makes no outbound update requests; the Help menu opens the public releases page in the user's own browser when explicitly clicked.
3. **Direct ODBC database writes from automation (`automation`):** Linking external ODBC drivers and opening remote database sockets violates CurveBook's pure-Rust, zero-egress architecture. External pipelines read CurveBook's deterministic CSV/JSON/Parquet-compatible outputs and write to databases using their own tooling.
4. **Emailing sheets, families, or projects from the toolbar (`data-import-export`):** CurveBook is not an email client and performs zero network egress; export files locally and share through the user's own tools.
5. **Emailing all graphs and layouts as PDF (`data-import-export`):** Direct email dispatch violates zero-egress boundaries; use local PDF export instead.

### Cross-Cutting Architectural & Clean-Room Boundaries

Three closely related boundaries intersect security, portability, and clean-room rules (classified primarily under §1 or §3):

- **No live OS Office driving or OLE/COM/AppleScript embedding (primarily §3):** CurveBook never embeds live-linked graphs inside external presentation apps, never embeds live spreadsheet workbooks or external OLE equation editors on graphs/layouts, never paste-links via OLE/COM, never drives external spreadsheets from macros, and never automates Microsoft Office or AppleScript live. *Instead:* CurveBook exports clean, standalone, cross-platform `.docx`, `.pptx`, SVG, and PDF files and supports native math markup.
- **No reverse-engineered legacy binary `.pzf` project formats (primarily §3):** Obsolete proprietary binary `.pzf` files are refused cleanly with conversion guidance, and CurveBook never writes lossy legacy binary project formats. Clean-room interoperability covers documented `.pzfx files` and `.prism files` only.
- **No unattended silent file-watchers mutating open projects (primarily §1):** External data changes trigger a visible notice and refresh only when the scientist confirms.

---

## 3. Product-Identity Boundaries

CurveBook is a scientific analysis and figure instrument—designed like a drafting table holding white paper and calibrated tools ([`docs/design-philosophy.md` §1.3](../design-philosophy.md#13-the-feel-of-curvebook-drafting-table-and-calibrated-instrument), `DP2.5`, `U13`). Holding these product-identity boundaries prevents CurveBook from bloating into six adjacent product categories, while preserving crisp boundaries for every real scientific need.

### 3.1 Not a Dedicated Vector Illustration Editor

- **What CurveBook declines:**
  - *Canvas artwork tools:* sticky drawing-tool modes, shape-constraint drawing toggles, object grouping/ungrouping hierarchies, arbitrary object rotation handles, arbitrary-angle text or tick-label rotation, arrowhead and end-cap style libraries, bent or capped line-with-text primitives, infinite zoomable artboards, and screen-sampling eyedroppers.
  - *Graphic-design colour & texture studios:* colour wheels, RGB/CMYK/HSL slider pickers across formatting surfaces, hatching/texture fill patterns (which create moiré chartjunk), independent plot-area/background/axis-frame colours, transparent or dashed axis lines, custom character/font-glyph markers, and decorative area fills under survival curves or arrow-chain connecting lines.
  - *Direct-canvas geometry nudging & micro-styling overrides:* dragging axis ends to reshape plots, dragging axis break handles, free-dragging axis titles or tick numbering, per-component axis-numbering font/colour pickers, decoupling legend order from plotted series order, connecting-line colour decoupled from series colour, gap-at-symbols line breaks, connecting lines drawn in front of symbols, legend swatch shape toggles, individual error-bar/whisker/summary-crossbar micro-knobs, per-individual-bar or per-group box/width/border overrides (including table-selection bar styling and index-based per-point style copying), per-level multi-channel symbol styling, multiple stacked arbitrary text labels on a single bar, per-bracket styling/direction/spacing overrides, unequal manual bracket leg dragging, custom asterisk builders, arbitrary *N*th-row point skipping, and legacy EPS/WMF/EMF+ vector exports.
- **CurveBook's crisp boundary:** CurveBook produces publication-grade figures natively using unified stroke and typography roles (`F2.2`, `F3.1`), perceptually uniform CVD-safe palettes with one clean hex input for custom palettes, fixed legible tick-label rotations (`0° / 45° / −45° / 90°`), exact numeric axis lengths and break bounds, deterministic beeswarm placement, simple callout arrows, single-point outlier highlighting, clean non-statistical grouping brackets, and **editable SVG/PDF export** for seamless handoff to a dedicated vector illustration editor whenever bespoke artwork is needed.

### 3.2 Not a General-Purpose Spreadsheet or Wet-Lab Bench Calculator

- **What CurveBook declines:**
  - *Spreadsheet mechanics & live OLE bridges:* typing `=` into arbitrary grid cells, clicking grid cells to assemble cell-coordinate formulas, spreadsheet-style delete-block-and-shift operations (which corrupt row alignment across paired and linked columns), arbitrary background colour tinting on data or result cells, embedding opaque external spreadsheet workbooks or OLE spreadsheet/equation objects inside project files, paste-linking external spreadsheets via OLE/COM, and live OS Office automation bridges (sending graphs directly to external presentation or word-processor applications via OLE/COM/AppleScript).
  - *Legacy binary formats & wet-lab bench calculators:* opening or writing obsolete proprietary binary `.pzf` project files, standalone reagent stock-dilution calculators, radioactive isotope half-life decay calculators, specific-activity calculators, and radioactivity-count conversions (to stock concentration, radioligand molar concentration, binding sites per cell, or receptor amount per mg protein).
- **CurveBook's crisp boundary:** CurveBook provides structured scientific tables with clear-cells or whole-row/whole-column deletion to protect paired integrity, column-level calculated formulas using searchable named column references (where unit conversions can be written explicitly when needed), values-only or explicitly refreshed file-linked imports, clean-room `.pzfx files` and `.prism files` interoperability, and standalone cross-platform `.docx`, `.pptx`, SVG, and PDF exports.

### 3.3 Not a Desktop Publishing or Poster-Layout Package

- **What CurveBook declines:** Decorative borders around graphs on layouts, cropping placed live graphs (which risks clipping axes, labels, or observations), rotating placed graphs on layouts, object/panel position-lock hierarchies, exact X/Y page coordinate entry boxes for layout elements, inner/outer picture border-position chrome, patterned/filled legend boxes and per-textbox border/fill styling matrices, bitmap cropping/stretching of typeset equations, obsolete DTP picture formats (BMP, GIF, PSD, PCX, TGA, ICO, PICT, WMF/EMF, PDF-as-raster), gallery thumbnail contact-sheet printing, multi-page tiled poster printing, and coupling screen zoom level to printed font size.
- **CurveBook's crisp boundary:** CurveBook supports clean multi-panel scientific figure grids, alignment and distribution, standard scientific image assets (PNG, JPEG, TIFF, SVG), live native typeset equations, crop-to-content figure export, and crisp vector PDF export for external poster or journal page assembly.

### 3.4 Not a Proprietary In-App Scripting IDE or Monte Carlo Studio

- **What CurveBook declines:** A proprietary in-project scripting language, an in-app script editor, a step-through script debugger and watch panel, proprietary macro loops over files/sheets/counts, script-driven OS clipboard copy/paste automation, spreadsheet-macro bridges, and GUI-scripted repeated Monte Carlo simulation loops.
- **CurveBook's crisp boundary:** CurveBook is headless-first. Scientists automate batch analysis, repeated simulation, and pipeline integration in shell, Python, or R using their own editor, driving `curvebook-cli`, declarative batch manifests, structured JSON command logs, and MCP over deterministic files and streams—never hijacking the OS clipboard.

### 3.5 Not an Estimator-Proliferation or Legacy-Quirk Museum

- **What CurveBook declines:**
  - *Competing residual normality batteries:* four-test normality menus (Anderson–Darling, D'Agostino–Pearson, Kolmogorov–Smirnov alongside Shapiro–Wilk) in ANOVA, multiple regression, and nonlinear fitting.
  - *Inferior or redundant CI and test menus:* Woolf logit odds-ratio CI, Katz approximate relative-risk CI, their `+0.5` zero-cell adjustments, Wilson/Brown hybrid proportion CI, a third proportion CI menu, Newcombe–Wilson continuity-correction sub-variants, Clopper–Pearson ROC cutoffs alongside Wilson, design-based REML denominator df alongside Kenward–Roger and Satterthwaite, user-selected CI methods for transformed equation parameters, and legacy-package log-rank / trend test compatibility toggles.
  - *Algebraically redundant outputs & niche wrappers:* reporting Cohen's *f* beside $\eta^2_p$, predictor $R^2$ beside VIF ($R^2 = 1 - 1/\text{VIF}$), reciprocal parameters (`1/HR`, `1/RR`, `1/slope` — reversed hazard ratios come from explicit reference-group / contrast-direction selection per [`SC-A1.3`](01-scientific-correctness-and-reporting.md) and [`EW-A09`](02-everyday-desktop-workflows.md), while `1/OR` remains only for already-shipped `R34.15` backward compatibility), separate detached SE blocks, 10th-order built-in polynomials, duplicate Hill enzyme parameterizations, standalone stripped-down standard-curve interpolation wrappers, binary single-star *P* styles, hyper-specific adjacent-row three-way comparison presets, per-group heterogeneous box-whisker definitions, mixed stacked/interleaved bar arrangements on one axis, and competing ad-hoc dendrogram subtree sorts.
- **CurveBook's crisp boundary:** CurveBook offers one cited, oracle-verified default estimator per quantity alongside well-justified modern alternatives (e.g., pooled Shapiro–Wilk + Q–Q plot for residuals; Wilson score + Clopper–Pearson for proportions; Koopman/Baptista–Pike score/exact intervals handling zero cells natively; Kenward–Roger + Satterthwaite for REML; optimal leaf ordering for dendrograms; user equation DSL for custom parameterizations; command search routing standard-curve interpolation directly to Nonlinear Regression).

### 3.6 Not an Invisible Preference Maze or Nagging Modal Workflow

- **What CurveBook declines:**
  - *Micro-preference sprawl:* preferences for default Y-axis title position, default scatter arrangement, comparison-label abbreviation character counts, zoom reset on sheet switch, on-screen antialiasing toggle, drawing-object default styling, clone-dialog thumbnail size, GUI off-switches for crash recovery, per-metric `R²` "Save as Default" toggles, separate model-comparison $\alpha$ knobs, and decoupling outlier counting from fit weighting.
  - *Nagging modals, hidden state & redundant chrome:* global "do-not-show-again" alert suppression, modal prompts asking whether to apply point styling to one or all graphs, forced modal graph-type choosers on first visit, experimental-feature UI badges, hidden modifier-key global batching, silently importing equations from opened external files into the user's global library, coupling graph axis/legend mapping inside statistical ANOVA dialogs, redundant sheet-type switcher bars or dedicated toolbar buttons for individual analyses (such as logistic regression), persistent modal legacy compatibility modes, and legacy auto-freeze workarounds for silent default drift.
- **CurveBook's crisp boundary:** CurveBook relies on sound, visible defaults, explicit reusable figure styles and named analysis templates, immediate Undo over routine confirmations, preserved executed methods across versions (`SP4.3`), stable `Analyze` / Command Search discovery (`DP2.2`, `U10`), and clean separation between statistical model setup and graph Inspector styling (`DP2.1`).

---

## 4. Headless-Only, Consolidated & Demand-Gated Backlog

Unlike the permanently declined boundaries in §1–§3 above, unscheduled backlog themes are **not** rejected on scientific, security, or product-identity grounds. They fall into three distinct staging buckets outside the **Before 1.0** (`Pre-1.0`) and **After 1.0** (`1.x`) committed specifications:

### 4.1 Headless-Only (Engine, CLI, MCP & Interop Seams)

Capabilities that belong in `curvebook-engine`, `curvebook-cli`, MCP, or `.pzfx`/`.prism` file-format layers without adding desktop UI controls (alongside the `Headless` capabilities committed in [`02`](02-everyday-desktop-workflows.md) and the architectural seams preserved in [`04`](04-1x-compatibility-and-extensibility.md#22-headless-only-preservation-matrix)). Key backlog themes include:

- **CLI & headless automation:** silent command-line execution, sheet navigation and cell insertion commands, scriptable graph/title/limit updates, linked-file import commands, startup flags, and manifest comments.
- **Programmatic simulation & Monte Carlo:** headless column, contingency, and curve-fit Monte Carlo loops, parameterized noise/outlier injection, and tabulated simulation summaries.
- **Format & model round-trip depth:** engine-level graph formatting and plot-style attributes preserved on import/export, extended survival/Cox endpoint and grouping combinations, multiple-regression weighting, intercept, and likelihood-ratio options, nonlinear weighting powers, fit-flagging rules, and distribution plots, detailed multivariate/PCA output matrices, ANOVA model-term trees and unconstrained variance-component controls, and niche transform, contingency, and survival-FDR engine options.

### 4.2 Consolidated (Absorbed into Unified Surfaces)

Overlapping controls, scattered preferences, or redundant output toggles absorbed into unified existing surfaces rather than shipped as standalone features (`DP2.5` §5, `U10`). Key backlog themes include:

- **Unified figure & axis styling:** consolidating title/axis/font controls, custom bar baselines, extra ticks and shaded bands, date/time axis formatting, heatmap categorical ticks, colour-swatch persistence, and unified style-transfer controls into the existing Inspector and figure-style system.
- **Unified diagnostic, residual & summary plots:** consolidating normal Q–Q plots, multi-variable/replicate heatmaps, and residual/homoscedasticity diagnostics across ANOVA, *t*-tests, multiple regression, nonlinear fits, Cox Schoenfeld residuals, and linear/logistic regression.
- **Unified annotations, reporting & workspace defaults:** consolidating compact-letter, point-label, value-label, and embedded-table formatting, application default folders/info constants/graph shape, multiple-comparison volcano/sign/trend views, correlation CIs, shared example cloning and version copy, semicolon-delimited import, and automation output variables.

### 4.3 Demand-Gated (Parked Until Demand Clears U13)

Scientifically sound capabilities outside current **Before 1.0** (`Pre-1.0`) and **After 1.0** (`1.x`) commitments, parked until sustained user demand justifies their complexity cost. Major backlog themes span:

- **Multi-project in-window document tabs / multi-window tab strip:** In-window multi-project document tabs, project tab-strip switching, and tab-strip `Close Project` lifecycle controls remain parked in `Demand-gated` (matching [`docs/ROADMAP.md`](../ROADMAP.md) Parked and [`02-everyday-desktop-workflows.md` §1.2](02-everyday-desktop-workflows.md#12-coordination--cross-spec-dependencies)). `crates/ui-egui` currently operates single-project-per-window with sheet tabs inside the active project.
- **Graph formatting, types & annotations:** custom blank-cell/group gap spacing, per-colour opacity, hover value readouts, multi-object selection and alignment, probability/log-odds logistic views, rank and *P*-value-rank plots, covariance/correlation/$R^2$ heatmaps, and optional manual non-statistical callout/bracket styling.
- **Specialized statistics, survival & multivariate:** extended clustering and dendrogram cut-height/K-means gap outputs, detailed Cox global tests, pseudo-$R^2$, and reference-level toggles, nonlinear batch initial values, coordinate tables, and function plotting, exact *P* progress/cancellation and specialized *t*-test, multiple-regression, multiple-comparison, descriptive, ANOVA, linear-regression, correlation, contingency, equation-library, and ROC variants.
- **Transforms, import, tables & printing:** extended mathematical and pharmacology transform libraries, conditional/decimated text import and tagged info-block import, very large table scaling, summary entry variants, and bulk title dialogs, and detailed sheet/table printing options.
- **Workspace, layouts, axes & power simulation:** measurement-unit preferences, context-help triggers, and welcome-screen walkthroughs, linked axis limits and specialized log/prefix/suffix tick formats, prospective simulation design variants, OS version-history browsing, multi-project layout links and layout scaling, export colour-depth/TIFF-compression options, shared-file staleness alerts, and working-folder script overrides.

### 4.4 How a Backlog Item Graduates to a Specification

A `Demand-gated` (or backlog `Headless`/`Consolidate`) item can be promoted into [`docs/specs/01`–`04`](README.md#4-specification-index) only when it clears four sequential gates:

1. **Demonstrated real-world demand:** Recurring need reported across independent scientific workflows—not a one-off checkbox request.
2. **Zero integrity or policy conflict:** Verified compatible with every rule in [§1 Scientific Integrity](#1-scientific-integrity-non-goals) and [§2 Security, Privacy & Clean-Room](#2-security-privacy--clean-room-boundaries).
3. **Passes the U13 / DP2.5 admission test:** Explicitly passes all 9 admission questions (plus **Transfer** and **Disruption** if modifying an existing surface) in [`README.md` §2](README.md#2-the-u13--dp25-admission-test), demonstrating that neither visible nor hidden complexity degrades everyday bench workflows.
4. **Neutral specification & roadmap claim:** Authored as a self-contained clean-room requirement in the owning specification (`01`–`04`) and tracked as a scoped `R<m>.<n>` item in [`../ROADMAP.md`](../ROADMAP.md) using the canonical extension seams in [`../extending.md`](../extending.md).
