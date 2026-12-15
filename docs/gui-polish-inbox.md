# GUI polish inbox

This is the working record for [R10.65](ROADMAP.md#r1065-gui-polish-backlog-from-the-screenshot-loop). Append an unchecked entry as soon as someone spots a rough edge in the live GUI or a screenshot. One sentence is enough. Add the screen or screenshot reference when available, and keep the review moving. Keep fixed findings in this list.

**Scope: GUI bugs and visual polish only.** Record how screens look and behave: layout, styling, labels, controls, and navigation. Don't record the statistics behind a screen, such as a poor fit, a wrong model choice, or a questionable diagnostic. Those belong in a GitHub issue or their own roadmap item, not on this branch.

Each fix is its own pull request on a prefixed branch (`bugfix/`, `feature/`), with a title ending in `(R10.65)`; several findings may share one PR when they touch the same surface. Give GUI bugs priority when choosing what to fix. Use [the visual design spec](design-language.md) and [the interaction spec](interface-design.md). When a visual change needs feedback, show the same screen before and after the change so the reviewer can steer the next pass.

Pin each fix with a test in the owning module or a `WorkflowRun` test. Control and MCP can bring the app to the right screen for inspection. Claims about what a person can do in the GUI need human-path evidence under [Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity). Once verified, check the entry and include that update with the fix and its test in one commit.

## Screenshot loop findings (2026-12-05)

- [ ] **Analyze Data count disagrees.** From the `Dose response` XY table, the dialog header says 31 compatible analyses while the link says "Show all compatible analyses (28)". Both must come from one count. A fix (one shared `AnalyzeDialogState::compatible_entry_count`) was drafted on 2026-12-05 but has not landed on `main`.
- [ ] **Stray "Pairwise / CLD" label.** It is drawn at the top right of every graph, including an XY graph with no comparisons. Show it only when the graph has comparisons to label, or remove it. *Source check 2026-12-15: the literal is no longer on `main`; confirm on screen before closing.*
- [ ] **Analyze Data subtitle is English-only.** The dialog subtitle ("… | N compatible analyses") and its "Active Sheet" fallback are built with `format!` in `analyze_picker.rs` and never pass through the locale catalog.
- [ ] **Fitted curve missing from the XY graph.** `Dose response` has a 4PL fit (`Nonlinear regression`), but the graph joins the points with straight lines and draws no curve. Decide whether a new XY graph of a fitted table should show the fit, or whether only the fixture should add it.
- [ ] **Default data-set name "A" in the legend.** A single unnamed data set shows the placeholder "A". Decide whether a lone unnamed data set needs a legend at all; name the column in the fixture either way.
- [ ] **Analyze Data subtitle looks like an alert.** The neutral "source | N compatible analyses" line uses the same filled blue banner (`analyze.status_banner`) as validation messages, so nothing distinguishes information from a problem.
- [ ] **Heavy black scroll bars** in the navigator, the results table, and the Analyze Data dialog. Check width, colour, and hover against `design-language.md`. Cause: `platform_scroll_style_for` (`tokens.rs`) sets `foreground_color = true`, so egui paints the handle in the text colour, at 60% opacity when the pointer is over the pane and 100% when it is over the bar. With `scroll_bar_thickness` at 10 pt, the result is a solid black pill. macOS overlay bars are a translucent mid-grey and narrower. Add a muted scroll-handle colour token instead of reusing the text colour.
- [ ] **Toolbar labels cut off at 1440×900:** "Analyze…", "Search sheets, anal…", and "Export Figure…", which wraps to two lines.
- [ ] **Identical gallery icons for bar graphs.** The graph-type strip above a bar graph shows three identical diamond icons that do not say what each type is.
- [ ] **"Analyze…" disabled on a graph without a reason.** Confirm that this is intended and that the button gives the reason (tooltip or `disabled_reason`).
- [ ] **Table type is hard to find.** On a data table, the only place that names the type is the small inspector line "XY  •  20×7" (`table_selection.rs`), plus a hover card in the navigator. "XY" is a bare code with no "table" and no explanation, and nothing near the grid or the window title names the type. Seen on the realistic sample (XY table, 7 data sets × 3 replicates).
- [ ] **"20×7" reads as rows × columns but counts data sets.** `TableArchetype::column_count` returns data sets, so a grid showing X plus 21 Y columns says "×7". The same string appears in the inspector, the navigator hover card, and the Analyze Data picker. Spell it out (for example "20 rows, 7 data sets, 3 replicates").
- [ ] **One navigator icon for every table type.** `sheet_section_icon` picks the icon by section, so XY, Column, Grouped, and Survival tables all show the same grid icon. The welcome gallery already has per-type icons (`gallery.rs`) that the navigator could reuse.
- [ ] **No sign that data sets continue off-screen.** With 7 replicate data sets, four are off to the right, but on macOS the floating horizontal scroll bar stays hidden until hover. The partly visible last column shows "0....", which looks like a too-narrow column rather than more data. Consider a dormant visible bar or an edge fade on the grid.
- [ ] **Results view: tab label cut off with room to spare.** "Derived values & confidenc…" is truncated even though the tab strip has free space before "Copy".
- [ ] **Results view: "View source data" and "View graph" look like plain text.** They sit in a grey band with no button or link styling.
- [ ] **Results view: mixed number formats in one column.** The Hougaard column shows "1.649" next to "1.6019". The Dependency column shows "4.441e-16" (rounding noise) next to plain "0".
- [ ] **Results view: wasted space and crowded footnotes.** The table uses about a third of the pane and leaves the rest empty. Meanwhile, the footnote is one long run-on paragraph that hides key numbers (status, R², DF) in about 150-character lines, past the 540 pt (about 75 characters) limit for interface prose in V5.9.
- [ ] **Interpret panel: uneven cards.** The Hougaard card is narrower than the cards below it, so the right edges don't line up. Each card's "Copy" is indented plain text, and "Inspect Details" is centred text that doesn't look clickable.
- [ ] **Interpret panel: cryptic summary.** "1 pass / 9 warn / 0 viol" uses abbreviations, and two different toggle styles sit one above the other ("Assumptions / Methods" and "All / Flagged").
- [ ] **Warning banner: truncated text and unstyled actions.** The orange banner cuts off at "Hougaard's ske…", and its four actions ("Constraints", "Compare vs. Horizontal Line", "Why?", "Dismiss") are plain words with no button styling.
- [ ] **Status bar: truncated source name and raw model ID.** The breadcrumb cuts the source table name to "…m…" despite free space, and it shows the internal ID `log_agonist_vs_response_normalized` instead of the model's label "log(agonist) vs. normalized response".
- [ ] **Navigator doesn't show the open result.** With a result sheet open, the Results section is cut off at the bottom of the navigator: the current sheet is half visible and not highlighted, and a lone "▸ Family" label floats below it.
- [ ] **Toolbar buttons move between sheet types.** "Analyze…" is the first button on a data table but the fourth on a result sheet, so the same action is in a different place.
- [ ] **A mouse click draws a focus ring around the whole centre pane.** In single-pane mode, any click in the work area sets `single_click_in_pane`, and `draw_focus_ring_if_active` (`center_stage.rs`) strokes a 2 pt `focus_ring` outline around the entire pane. This breaks V2.6 and V7.3: a 2 pt accent outline means keyboard focus and nothing else, and it belongs on the focused control or grid cell. The pane cue in V2.5 is a 2 pt bar on the focused split-pane header, which only matters when there are two panes. The outline also makes chrome louder, against V1.4, and it uses a reserved 2 pt stroke for something the spec doesn't allow (V6.4). It paints with a raw `Stroke::new(2.0, …)` instead of `paint_focus_ring_snapped` and `stroke_focus_pt` (V6.7).
- [ ] **The work doesn't stand out from the window.** The spec already gives sheet content a white card raised from a light grey backdrop by a hairline edge and an elevation shadow, not a border (V3 tier 1, V3.1, V3.3), and figure paper stays white (V3.4). But the results card stretches edge to edge in the centre pane, so its edges sit on the pane's edges and the backdrop never shows. With no backdrop visible, the card effect disappears: the empty white below the table reads as unused space inside the pane, not as space around the work. The fix is margins, not a darker grey. Proposed treatment by sheet type:
  - **Graphs and layouts** have a real page boundary: show white paper on the backdrop with space on all four sides and the elevation shadow.
  - **Result tables** are small and bounded: size the card to its content, keep the footnotes inside it, and leave a backdrop margin around it. Cap very wide tables at the pane width and let them scroll. This also removes any need for the pane focus ring (see the entry above).
  - **Data grids** are open-ended like a spreadsheet: keep them full width, but give them a small backdrop gutter and a visible card edge so the grid reads as a sheet rather than part of the window.
- [ ] **Results banner names the wrong thing and miscounts.** It reads "Ambiguous / unbounded fits in 1 of 4 datasets (Confidence Interval)" while the table shows two data sets with unbounded intervals. The fallback in `format_nl_ambiguity_headline` (`workspace_dialogs.rs`) assumes data sets are columns. On a tab that lists data sets as rows ("LogEC50 [name]"), it reports the "Confidence Interval" column heading as the failing data set. The banner should name the affected data sets and give a clear next step.
- [ ] **Internal setting names in messages (I6.8).** The fit footnote says "enable show_standard_errors", and the Parameter identifiability card says "enable identify_unstable_parameters". Use the labels people can find in the Parameters dialog. *Source check 2026-12-15: the `show_standard_errors` wording is no longer on `main`; `identify_unstable_parameters` still is.*
- [ ] **Interpret advice points to tabs that aren't there (I7.3).** The Hougaard card says to review the "Normal Q-Q / Diagnostics tabs", but the result's tab strip shows only Best-fit values, Derived values, Goodness of Fit, Residuals, and Area Under the Curve.
- [ ] **Mixed capitalisation on result tabs and links (I6.2).** "Goodness of Fit" and "Area Under the Curve (AUC)" use Title Case as I6.2 requires for tabs and buttons, but "Best-fit values & confidence intervals", "Derived values & confidence…", "View source data", and "View graph" use sentence case.
- [ ] **Primary toolbar action on a result is a noun (I4.1).** "Parameters…" should be a verb such as "Edit Parameters…".
- [ ] **The action strip reserves too much height for sparse contexts.** On the results screen, five actions occupy a small part of the window width while the fixed 60 pt card and its margins reserve a full-width 68 pt band. Review the shared strip height and icon-above-label layout across data, results, graphs, and layouts. Compare alternatives on macOS, Windows, and Linux, including scaling and longer translated labels.
- [ ] **Actions need to be recognizable before hover.** Copy and other inline actions blend into nearby labels and prose. Review the blanket no-fill/no-border rule in V3.6 and the guidance to signal affordance on hover against these actual screens. Establish a shared action treatment that people can recognize at rest on all three platforms, and verify it through real tasks.

## Design Philosophy pass findings (2026-12-13 to 2026-12-15)

Spotted while drafting the Design Philosophy (PR #388), mostly on the Graph Inspector and Project Navigator of the example project. The `#` numbers match that PR's working issues log.

### Graph Inspector (`Data` tab)

- [ ] **Ragged pill clouds for multi-option pickers (#1.1).** `All Color Palettes` wraps 8 variable-width pills over 4 rows and truncates "Okabe-Ito (Colorbl…" and "Paul Tol High-Contr…"; `CVD Swatch Preview` wraps and clips "Grayscale" at the bottom. Use an aligned dropdown with an inline swatch preview, keeping inline rows for a few short options (`V7.4`).
- [ ] **No consistent label convention or alignment (#1.2).** Bold and regular labels, colons and no colons (`Opacity:` vs. `Bar Border`), stacked and two-column rows, and "Horizontal Nudg…" truncated beside an oversized numeric box.
- [ ] **Flat `Advanced` dump (#1.3).** Expanding `Advanced` shows 8 unrelated controls in one column with no headers or dividers. Split it into small titled groups.
- [ ] **Primary choices buried (#1.4).** `Orientation` sits alone at the top while `Series Display` and the palette are inside `Advanced`. Promote graph-shaping controls; keep `Advanced` for rare parameters such as nudge.
- [ ] **Opacity slider geometry (#1.5).** Ticks, the `25% 50% 75% 100%` labels and the thumb (at 82%, drawn almost above 100%) use different scales. Align them, or drop the ticks when the readout already gives the value.
- [ ] **Mixed control layouts and loud swatches (#1.6).** 50/50 split buttons, off-axis two-column rows and pill clouds on one panel, with bright swatches competing with the graph. Commit to one left-aligned inspector grid and compact swatches.

### Project Navigator

- [ ] **`Family` looks like a sixth sheet category (#2.1).** It uses the same header, chevron, icon and count as the five sheet-type sections. Set it apart, for example as a docked sub-pane.
- [ ] **Double selection (#2.2).** Selecting `Figure 1` highlights it in both `Layouts` and `Family`. Keep one primary selection and a quiet "current" cue in `Family`.
- [ ] **`Family` tree lines imply a single chain (#2.3).** The connectors draw `Summary → ANOVA → Graph → Figure 1` although the figure has 2 sources and the graph 3. Show multi-source links honestly.
- [ ] **Heavy section headers (#2.4).** Full-width filled grey header pills are louder than the sheet names. Count pills were dropped in #394; check whether the header fill should become a light typographic header too.
- [ ] **Repeated category icons (#2.5, #4.3).** Each child row repeats its section's icon. #394 made row icons neutral; decide whether single-type sections need row icons at all (keep them in `Family` and flat search results). `V8.6` currently requires them, so the spec changes with the fix.
- [ ] **Subtitles truncate at the useful word (#2.6).** All four `Results`/`Graphs` subtitles end in `…` ("…Nonlinear …", "…One-Way …"), and `Figure 1 — Dose-Response …` truncates in `Family`. Keep rows to one line by default or shorten the secondary text.
- [ ] **Inconsistent header actions and top-bar chrome (#2.7).** `+` buttons on some sections only; a borderless folder icon beside a boxed `<<`; three header rows before the first sheet.
- [ ] **Selected-row icon nearly invisible (#2.8).** On the selected `Figure 1` rows the layout icon turns white on pale blue. Keep full contrast against the selection tint (`V2.9`).

### Chrome colour

- [ ] **`error` and `warning` hues 17° apart (#3.1).** In `ThemeSeeds::CANONICAL`, `error` is at 27.8° and `warning` at 45.0° OKLCH hue. Widen the hue or lightness gap; keep both paired with distinct icons and labels (`V2.5`).
- [ ] **`role_cat` reuses the warning hue (#3.2).** `CAT` role badges use the same 45.0° orange as warnings, against `V1.3` (one cue, one meaning). Move `role_cat` to a neutral or non-warning cue.

### Toolbar and icons

- [ ] **Unlabelled abstract toolbar icons (#4.1).** Beyond the three labelled anchors, about 30 toolbar buttons are icon-only, including opaque symbols (snowflake, scales, checkered seal, chain link). Keep icon-only for universal, frequent actions and give the rest short labels that survive 2–3× translation growth.
- [ ] **Mixed filled and outline icon styles (#4.2).** The toolbar mixes filled glyphs (`Save`, `Folder`, `Trash`, `House`) with thin outlines (`Undo`, `Scissors`, `Text`, `Export`), and `V8.2` splits Material Symbols (toolbar) from Phosphor (elsewhere). Unify weight and style across chrome.

### Scrollbars

- [ ] **Hidden overflow with macOS overlay scrollbars (#5.1).** Dense inspectors and results give no cue that content continues below (for example "Grayscale" clipped with no visible bar). Keep the OS convention but add a subtle overflow cue or a brief reveal on open and resize. Related to "No sign that data sets continue off-screen" above.
- [ ] **Small mouse grab target (#5.2).** A 5–6 pt thumb is hard to grab with a mouse on long tables. Keep the resting look; widen the hit area or the thumb on hover (`V4.6`).

### Controls and forms

- [ ] **Inline-option caps disagree (#6.1).** `V7.4` caps segmented controls at 4 short options, while the proposed `I5.7` dialog rule caps inline radio/checkbox rows at 3. Reconcile when the dialog-hygiene rules land.
- [ ] **Shipped inspectors drift from `V7.4` (#6.2).** Even where `V7.4` already names the right control (dropdown above 4 options, aligned slider with readout, no wrapping pills), the Graph Inspector diverges (see #1.1, #1.5). Audit inspectors and dialogs against `V7.4`.
