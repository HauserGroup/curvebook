# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

*(None yet since `v0.1.0-beta.4`.)*

## Highlights

- **Reuse an entire analysis and figure on new experimental data in one step.** Finished analyzing Monday's plate and just got Friday's replicates? You can now apply a donor table's full analysis, curve-fit, and graph pipeline straight onto an already-populated data table—no re-clicking dialogs or rebuilding figures from scratch. (#415)
- **Publication layouts without leaving the canvas.** You can now align multi-panel figures with smart and ruler guides, resize elements cleanly with 8-handle controls, enter physical units directly into size fields, link axes across panels with shared grid labels and reading-order panel badges, place direct labels on curves (scaling cleanly on resize), and edit titles or Greek symbols right in place with a redesigned inline text formatting toolbar and symbol popover. (#347, #349, #350, #355, #357, #414, #429, #433)
- **Figures that tell the truth about your experiment.** Nested-table graphs now summarize at the experimental-unit level instead of drawing inferential error bars from technical replicates, helping prevent accidental pseudoreplication on your plot. Bubble plots map area honestly, excluded points stay visibly marked, XY curves respect data gaps, custom brackets carry their provenance, and dismissible figure-design advisories and export preflight checks flag issues before you submit to a journal. (#337, #348, #349)
- **Noticeably faster on large plates, fits, and multi-sheet projects.** Big tables share memory structurally instead of deep-copying on every edit, statistical and nonlinear curve-fitting routines run leaner (from block-diagonal REML and linear-time Hommel corrections to faster bootstraps and curve scans), undo and redo replay without stalling on full-project checkpoints, and the desktop canvas renders on a clipped, cached vector engine for smoother panning and zooming. (#356, #369, #371, #404, #421)
- **Smaller, sharper manuscript PDFs.** PDF exports now subset the bundled Liberation Sans font to embed only the glyphs your figure actually uses, keeping journal-ready vector PDFs compact without losing Greek letters or math symbols. (#331)
- **Robust statistics, design analysis, and curve contrasts for scripted pipelines.** You can now compute trimmed means, robust spread estimates, design analysis, and pairwise curve contrasts from `curvebook-cli` and MCP clients. (#336)

## Improvements

- **Every disabled control and parameter section explains itself.** Hover over a grayed-out menu item or a statistical option in a dialog to see what it does or why it is unavailable for the current table. (#391)
- **Axis font sizes at your fingertips.** You can now adjust axis title and tick-label font sizes directly when styling a figure. (#427)
- **More honest statistical language.** Assumption checks that do not reject normality or equal variance are reported as informational notes rather than claiming an assumption "passed", AICc comparisons steer clear of hypothesis-testing phrasing, and every linearising transform flags its distortion caveats. (#332, #389)
- **A calmer, sharper workspace in Light and Dark mode.** Inspectors, forms, the Decimal Format dialog, Project Navigator, toolbar icons, error toasts, and Dark mode menus share a cleaner visual hierarchy, and search bars across the app now use fast fuzzy matching so you can jump straight to an analysis or equation from a partial name. (#324, #333, #338, #340, #354, #378, #392, #393, #394, #395, #396, #398)
- **Cleaner translations and smarter AI-assistant integration.** Scientific terminology is more consistent across supported interface languages, and the local MCP server adds MCP 2.0 protocol readiness with clearer tool guidance for AI assistants. (#323, #328, #359, #360)

## Fixes

- **PowerPoint and Word export dialog.** Exporting to `.pptx` or `.docx` from the desktop app now opens the native Save dialog as expected. (#402)
- **Off-canvas clipping, viewport margins, and rotated X-axis labels.** Long rotated tick labels, legends, equations, annotations, and plot-specific elements now stay cleanly inside figure bounds across chart builders and the Graphs view, with live drag previews, annotation clamping, and preflight warnings surfaced directly when anything still crowds an edge. (#427, #429, #430, #431, #432)
- **Smooth live annotation dragging.** Graph annotations now follow your pointer continuously while dragging instead of jumping only after mouse release. (#387)
- **Readable scrollbars on Linux and Windows.** Desktop scrollbars now match the active theme instead of rendering as solid black bars. (#338)
- **Cleaner dashed curves, broken axes, and PDF font fallback.** Dense dashed lines, graphs with broken axes being resized, and embedded-font fallback in PDF export now render accurately. (#419)
- **Day-to-day polish in tables, fits, and notes.** Generated-X columns display cleanly, curve-fit initial guesses stay in sync when you switch datasets, edited notes flush reliably, and search shortcuts update immediately after preference changes. (#420)
- **No silent coercion on mixed factor columns.** Converting a table whose factor column mixes numbers and text now refuses lossless conversion with a clear explanation instead of silently coercing group labels. (#422)
- **Hardened numerical edge cases and cross-platform reliability.** Welch *t*-tests with infinite values, stratified CMH count detection, Poisson Hougaard weights, reduced curve-fit solvers, Windows path normalization, macOS clipboard behavior, modal keyboard focus, and CLI/MCP batch and task handling now hold up cleanly under edge-case inputs. (#351, #358, #362, #363, #364, #365, #366, #367, #368, #370, #377, #403, #413, #417, #423, #424)

## Known issues

- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
